//! The Windows calls behind [`super::engine`]; off Windows (dev, the sandbox's tests) plain std ones.

use std::fs::Metadata;
use std::path::{Path, PathBuf};

type Io<T> = std::io::Result<T>;

/// The folders Windows has its own "location" for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Known {
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Videos,
    Music,
    SavedGames,
}

pub const KNOWN: &[(Known, &str)] = &[
    (Known::Desktop, "Desktop"),
    (Known::Documents, "Documents"),
    (Known::Downloads, "Downloads"),
    (Known::Pictures, "Pictures"),
    (Known::Videos, "Videos"),
    (Known::Music, "Music"),
    (Known::SavedGames, "Saved Games"),
];

/// `link` leads to `target`.
pub fn points_to(link: &Path, target: &Path) -> bool {
    let norm = |p: &Path| crate::actions::shell_path(p).trim_end_matches(['\\', '/']).to_lowercase();
    std::fs::read_link(link).is_ok_and(|t| norm(&t) == norm(target))
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    pub fn not_plain(_: &Metadata) -> bool {
        false
    }

    pub fn copy_file(a: &Path, b: &Path, on: &mut dyn FnMut(u64) -> bool) -> Io<()> {
        let n = std::fs::copy(a, b)?;
        std::fs::File::options().write(true).open(b)?.set_modified(std::fs::metadata(a)?.modified()?)?;
        if on(n) {
            Ok(())
        } else {
            Err(std::io::Error::other("stopped"))
        }
    }

    pub fn copy_link(a: &Path, b: &Path) -> Io<()> {
        make_link(b, &std::fs::read_link(a)?)
    }

    pub fn is_junction(p: &Path) -> bool {
        std::fs::symlink_metadata(p).is_ok_and(|m| m.file_type().is_symlink())
    }

    pub fn copy_dir_streams(_: &Path, _: &Path) -> Io<()> {
        Ok(())
    }

    pub fn shut_moved(_: &Path) -> Io<()> {
        Ok(())
    }

    pub fn copy_security(_: &Path, _: &Path, _: bool, _: bool) -> Io<()> {
        Ok(())
    }

    pub fn copy_dir_look(_: &Path, _: &Path) -> Io<()> {
        Ok(())
    }

    pub fn make_link(link: &Path, target: &Path) -> Io<()> {
        std::os::unix::fs::symlink(target, link)
    }

    pub fn remove_link(link: &Path) -> Io<()> {
        std::fs::remove_file(link)
    }

    pub fn holders(_: &[PathBuf]) -> Vec<String> {
        Vec::new()
    }

    pub fn known_path(_: Known) -> Option<String> {
        None
    }

    pub fn set_known(_: Known, _: &str) -> Result<(), String> {
        Err("只在 Windows 上".into())
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
    use std::os::windows::io::AsRawHandle;
    use windows::core::{GUID, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{LocalFree, ERROR_HANDLE_EOF, HANDLE, HLOCAL, WIN32_ERROR};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SetNamedSecurityInfoW,
        SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{
        GetAce, GetSecurityDescriptorControl, SetFileSecurityW, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION,
        LABEL_SECURITY_INFORMATION, OBJECT_SECURITY_INFORMATION, OWNER_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED,
        UNPROTECTED_DACL_SECURITY_INFORMATION,
    };
    use windows::Win32::Storage::FileSystem::{
        CopyFileExW, FindClose, FindFirstStreamW, FindNextStreamW, FindStreamInfoStandard, SetFileAttributesW,
        COPYPROGRESSROUTINE_PROGRESS, COPY_FILE_FAIL_IF_EXISTS, COPY_FILE_NO_BUFFERING, FILE_FLAGS_AND_ATTRIBUTES,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_WRITE_ATTRIBUTES,
        LPPROGRESS_ROUTINE_CALLBACK_REASON, WIN32_FIND_STREAM_DATA,
    };
    use windows::Win32::System::Ioctl::{FSCTL_GET_REPARSE_POINT, FSCTL_SET_REPARSE_POINT};
    use windows::Win32::System::RestartManager::{
        RmEndSession, RmGetList, RmRegisterResources, RmStartSession, CCH_RM_SESSION_KEY, RM_PROCESS_INFO,
    };
    use windows::Win32::System::IO::DeviceIoControl;

    const REPARSE: u32 = 0x400;
    const DIRECTORY: u32 = 0x10;
    /// Recall-on-open / on-data-access: a cloud file whose content may not be here.
    const RECALL: u32 = 0x4_0000 | 0x40_0000;
    const INHERITED: u8 = 0x10;

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain([0]).collect()
    }

    fn io(e: windows::core::Error) -> std::io::Error {
        let c = e.code().0 as u32;
        if c >> 16 == 0x8007 {
            std::io::Error::from_raw_os_error((c & 0xffff) as i32)
        } else {
            std::io::Error::other(e.message())
        }
    }

    fn check(e: WIN32_ERROR) -> Io<()> {
        if e.is_ok() {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(e.0 as i32))
        }
    }

    /// A cloud placeholder or a reparse point that is no link: copying it would not copy what it stands for.
    pub fn not_plain(md: &Metadata) -> bool {
        let a = md.file_attributes();
        a & RECALL != 0 || (a & REPARSE != 0 && !md.file_type().is_symlink())
    }

    unsafe extern "system" fn progress(
        _: i64,
        done: i64,
        _: i64,
        _: i64,
        _: u32,
        _: LPPROGRESS_ROUTINE_CALLBACK_REASON,
        _: HANDLE,
        _: HANDLE,
        data: *const core::ffi::c_void,
    ) -> COPYPROGRESSROUTINE_PROGRESS {
        // SAFETY: `data` is the live `on` passed by `copy_file`, used by this thread only.
        let on = unsafe { &mut *(data as *mut &mut dyn FnMut(u64) -> bool) };
        COPYPROGRESSROUTINE_PROGRESS(u32::from(!on(done as u64))) // 0 go on, 1 cancel
    }

    /// The file with its streams, attributes and times, written past the cache (`engine::flush`). `on`: bytes
    /// so far; false = stop.
    pub fn copy_file(a: &Path, b: &Path, on: &mut dyn FnMut(u64) -> bool) -> Io<()> {
        let mut on = on;
        let data = &raw mut on;
        // SAFETY: NUL-terminated paths; `data` outlives the call.
        unsafe {
            CopyFileExW(
                PCWSTR(wide(a).as_ptr()),
                PCWSTR(wide(b).as_ptr()),
                Some(progress),
                Some(data as *const core::ffi::c_void),
                None,
                COPY_FILE_FAIL_IF_EXISTS | COPY_FILE_NO_BUFFERING,
            )
        }
        .map_err(io)?;
        times(a, b)
    }

    fn open(p: &Path, access: u32) -> Io<std::fs::File> {
        std::fs::OpenOptions::new()
            .access_mode(access)
            .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
            .open(p)
    }

    fn times(a: &Path, b: &Path) -> Io<()> {
        let md = std::fs::symlink_metadata(a)?;
        let t = std::fs::FileTimes::new().set_created(md.created()?).set_modified(md.modified()?);
        open(b, FILE_WRITE_ATTRIBUTES.0)?.set_times(t)
    }

    /// Attributes and times of a folder.
    pub fn copy_dir_look(a: &Path, b: &Path) -> Io<()> {
        times(a, b)?;
        // read-only, hidden, system, archive, not-indexed
        let keep = std::fs::symlink_metadata(a)?.file_attributes() & (0x1 | 0x2 | 0x4 | 0x20 | 0x2000);
        let attrs = if keep == 0 { 0x80 } else { keep };
        // SAFETY: NUL-terminated path.
        unsafe { SetFileAttributesW(PCWSTR(wide(b).as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(attrs)) }.map_err(io)
    }

    struct Sd(PSECURITY_DESCRIPTOR);

    impl Drop for Sd {
        fn drop(&mut self) {
            // SAFETY: allocated by Windows for us, freed with LocalFree as documented.
            unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
        }
    }

    /// Whether `acl` has an entry of its own; `claim`: every entry becomes one (the copy has no such parent).
    fn own_entries(acl: *mut ACL, claim: bool) -> bool {
        if acl.is_null() {
            return false;
        }
        let mut own = false;
        // SAFETY: a valid ACL inside a live security descriptor that is ours to change.
        unsafe {
            for i in 0..u32::from((*acl).AceCount) {
                let mut ace = std::ptr::null_mut();
                if GetAce(acl, i, &raw mut ace).is_ok() {
                    let h = ace.cast::<ACE_HEADER>();
                    if claim {
                        (*h).AceFlags &= !INHERITED;
                    }
                    own |= (*h).AceFlags & INHERITED == 0;
                }
            }
        }
        own
    }

    /// `b` gets `a`'s permissions. `root`: all of them, and none of its new parent's; below it only what an
    /// item doesn't inherit anyway.
    pub fn copy_security(a: &Path, b: &Path, root: bool, owners: bool) -> Io<()> {
        let mut ask = DACL_SECURITY_INFORMATION | LABEL_SECURITY_INFORMATION;
        if owners {
            ask |= OWNER_SECURITY_INFORMATION;
        }
        let (mut dacl, mut label) = (std::ptr::null_mut::<ACL>(), std::ptr::null_mut::<ACL>());
        let (mut owner, mut sd) = (PSID::default(), PSECURITY_DESCRIPTOR::default());
        // SAFETY: live out-pointers; `sd` is freed by `Sd`, the others point into it.
        check(unsafe {
            GetNamedSecurityInfoW(
                PCWSTR(wide(a).as_ptr()),
                SE_FILE_OBJECT,
                ask,
                Some(&raw mut owner),
                None,
                Some(&raw mut dacl),
                Some(&raw mut label),
                &raw mut sd,
            )
        })?;
        let _free = Sd(sd);
        let (mut control, mut rev) = (0u16, 0u32);
        // SAFETY: a valid descriptor, live out-pointers.
        unsafe { GetSecurityDescriptorControl(sd, &raw mut control, &raw mut rev) }.map_err(io)?;
        let shut = root || control & SE_DACL_PROTECTED.0 != 0;
        let mut set = OBJECT_SECURITY_INFORMATION(0);
        if own_entries(dacl, root) || shut {
            set |= DACL_SECURITY_INFORMATION
                | if shut { PROTECTED_DACL_SECURITY_INFORMATION } else { UNPROTECTED_DACL_SECURITY_INFORMATION };
        }
        if own_entries(label, root) {
            set |= LABEL_SECURITY_INFORMATION;
        }
        if owners {
            set |= OWNER_SECURITY_INFORMATION;
        }
        // the label last: the new drive's own permissions may not let us set one, the folder's do
        for part in [set & !LABEL_SECURITY_INFORMATION, set & LABEL_SECURITY_INFORMATION] {
            if part.0 == 0 {
                continue;
            }
            // SAFETY: the parts of the descriptor above, still alive.
            check(unsafe {
                SetNamedSecurityInfoW(
                    PCWSTR(wide(b).as_ptr()),
                    SE_FILE_OBJECT,
                    part,
                    owners.then_some(owner),
                    None,
                    Some(dacl),
                    (!label.is_null()).then_some(label.cast_const()),
                )
            })?;
        }
        Ok(())
    }

    fn control(f: &std::fs::File, code: u32, input: &[u8], output: &mut [u8]) -> Io<usize> {
        let mut n = 0u32;
        // SAFETY: the buffers are live and passed with their lengths.
        unsafe {
            DeviceIoControl(
                HANDLE(f.as_raw_handle()),
                code,
                (!input.is_empty()).then_some(input.as_ptr().cast()),
                input.len() as u32,
                (!output.is_empty()).then_some(output.as_mut_ptr().cast()),
                output.len() as u32,
                Some(&raw mut n),
                None,
            )
        }
        .map_err(io)?;
        Ok(n as usize)
    }

    fn set_reparse(b: &Path, dir: bool, data: &[u8]) -> Io<()> {
        if dir {
            std::fs::create_dir(b)?;
        } else {
            std::fs::File::create_new(b)?;
        }
        let r = open(b, FILE_WRITE_ATTRIBUTES.0).and_then(|f| control(&f, FSCTL_SET_REPARSE_POINT, data, &mut []));
        if r.is_err() {
            let _ = if dir { std::fs::remove_dir(b) } else { std::fs::remove_file(b) };
        }
        r.map(drop)
    }

    pub fn is_junction(p: &Path) -> bool {
        let mut buf = vec![0u8; 16 * 1024];
        let n = open(p, FILE_READ_ATTRIBUTES.0).and_then(|f| control(&f, FSCTL_GET_REPARSE_POINT, &[], &mut buf));
        n.is_ok_and(|n| n >= 4 && buf[..4] == 0xA000_0003u32.to_le_bytes())
    }

    /// A folder's own alternate data streams (a file's come with CopyFileEx).
    pub fn copy_dir_streams(a: &Path, b: &Path) -> Io<()> {
        let mut d = WIN32_FIND_STREAM_DATA::default();
        let name = wide(a);
        // SAFETY: NUL-terminated path, a live struct of the size this level wants.
        let find =
            match unsafe { FindFirstStreamW(PCWSTR(name.as_ptr()), FindStreamInfoStandard, (&raw mut d).cast(), None) }
            {
                Ok(h) => h,
                Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => return Ok(()), // none
                Err(e) => return Err(io(e)),
            };
        let mut r = Ok(());
        loop {
            let end = d.cStreamName.iter().position(|&c| c == 0).unwrap_or(d.cStreamName.len());
            let stream = std::ffi::OsString::from_wide(&d.cStreamName[..end]);
            let at = |p: &Path| {
                let mut s = p.as_os_str().to_owned();
                s.push(&stream);
                s
            };
            r = r.and_then(|()| {
                let was = std::fs::read(at(a))?;
                std::fs::write(at(b), &was)?;
                if std::fs::read(at(b))? == was {
                    Ok(())
                } else {
                    Err(std::io::Error::other("附加的数据流对不上"))
                }
            });
            // SAFETY: the live handle and struct from above.
            if r.is_err() || unsafe { FindNextStreamW(find, (&raw mut d).cast()) }.is_err() {
                break;
            }
        }
        // SAFETY: ours, closed once.
        let _ = unsafe { FindClose(find) };
        r
    }

    /// `<drive>:\Moved` once a program is in it: anyone may still put things there, but only administrators may
    /// rename or replace the folder itself (the program's old path in Program Files leads through it).
    pub fn shut_moved(p: &Path) -> Io<()> {
        const SDDL: windows::core::PCWSTR = windows::core::w!(
            "O:BAD:P(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)(A;;0x1200af;;;AU)(A;OICIIO;0x1301bf;;;AU)(A;OICI;0x1200a9;;;BU)"
        );
        let mut sd = PSECURITY_DESCRIPTOR::default();
        // SAFETY: a constant string; the descriptor is freed by `Sd`. SetFileSecurityW leaves what is inside alone.
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(SDDL, 1, &raw mut sd, None).map_err(io)?;
            let sd = Sd(sd);
            let what = OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION;
            SetFileSecurityW(PCWSTR(wide(p).as_ptr()), what, sd.0).ok().map_err(io)
        }
    }

    /// The link itself, whatever it points to.
    pub fn copy_link(a: &Path, b: &Path) -> Io<()> {
        let mut buf = vec![0u8; 16 * 1024];
        let n = control(&open(a, FILE_READ_ATTRIBUTES.0)?, FSCTL_GET_REPARSE_POINT, &[], &mut buf)?;
        set_reparse(b, std::fs::symlink_metadata(a)?.file_attributes() & DIRECTORY != 0, &buf[..n])
    }

    /// A junction (needs no right of its own, unlike a symlink).
    pub fn make_link(link: &Path, target: &Path) -> Io<()> {
        let shown = crate::actions::shell_path(target);
        let print: Vec<u16> = shown.encode_utf16().collect();
        let subst: Vec<u16> = format!(r"\??\{shown}").encode_utf16().collect();
        let (p, s) = ((print.len() * 2) as u16, (subst.len() * 2) as u16);
        let mut d = Vec::new();
        d.extend(0xA000_0003u32.to_le_bytes()); // IO_REPARSE_TAG_MOUNT_POINT
        d.extend((8 + s + 2 + p + 2).to_le_bytes()); // the data after this header
        d.extend(0u16.to_le_bytes());
        for v in [0, s, s + 2, p] {
            d.extend(v.to_le_bytes());
        }
        for part in [subst, print] {
            part.iter().chain([&0]).for_each(|u| d.extend(u.to_le_bytes()));
        }
        set_reparse(link, true, &d)
    }

    pub fn remove_link(link: &Path) -> Io<()> {
        std::fs::remove_dir(link)
    }

    /// The programs that have one of `files` open (Windows' Restart Manager), by name.
    pub fn holders(files: &[PathBuf]) -> Vec<String> {
        if files.is_empty() {
            return Vec::new();
        }
        let names: Vec<Vec<u16>> =
            files.iter().map(|p| crate::actions::shell_path(p).encode_utf16().chain([0]).collect()).collect();
        let ptrs: Vec<PCWSTR> = names.iter().map(|n| PCWSTR(n.as_ptr())).collect();
        let mut session = 0u32;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        let mut out: Vec<String> = Vec::new();
        // SAFETY: live buffers with their lengths; the session is ended below.
        unsafe {
            if RmStartSession(&raw mut session, None, PWSTR(key.as_mut_ptr())).is_err() {
                return out;
            }
            if RmRegisterResources(session, Some(&ptrs), None, None).is_ok() {
                let mut list = vec![RM_PROCESS_INFO::default(); 32];
                let (mut need, mut n, mut why) = (0u32, list.len() as u32, 0u32);
                let r = RmGetList(session, &raw mut need, &raw mut n, Some(list.as_mut_ptr()), &raw mut why);
                if r.is_ok() || r.0 == 234 {
                    for p in &list[..(n as usize).min(list.len())] {
                        let end = p.strAppName.iter().position(|&c| c == 0).unwrap_or(p.strAppName.len());
                        let name = String::from_utf16_lossy(&p.strAppName[..end]);
                        if !name.is_empty() && !out.contains(&name) {
                            out.push(name);
                        }
                    }
                }
            }
            let _ = RmEndSession(session);
        }
        out.truncate(3);
        out
    }

    fn guid(k: Known) -> GUID {
        use windows::Win32::UI::Shell as s;
        match k {
            Known::Desktop => s::FOLDERID_Desktop,
            Known::Documents => s::FOLDERID_Documents,
            Known::Downloads => s::FOLDERID_Downloads,
            Known::Pictures => s::FOLDERID_Pictures,
            Known::Videos => s::FOLDERID_Videos,
            Known::Music => s::FOLDERID_Music,
            Known::SavedGames => s::FOLDERID_SavedGames,
        }
    }

    pub fn known_path(k: Known) -> Option<String> {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY};
        // SAFETY: the returned string is copied, then freed as documented.
        unsafe {
            let p = SHGetKnownFolderPath(&guid(k), KF_FLAG_DONT_VERIFY, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0.cast()));
            s
        }
    }

    /// What Explorer's "Location" tab sets, for this user.
    pub fn set_known(k: Known, path: &str) -> Result<(), String> {
        use windows::core::HSTRING;
        use windows::Win32::UI::Shell::SHSetKnownFolderPath;
        // SAFETY: the string outlives the call.
        unsafe { SHSetKnownFolderPath(&guid(k), 0, None, &HSTRING::from(path)) }
            .map_err(|e| format!("Windows 没让改这个文件夹的位置：{}", e.message()))
    }
}

pub use imp::*;
