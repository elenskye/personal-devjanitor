//! Row actions on a scanned item: show it in Explorer, move it to the Recycle Bin. The page passes only
//! (drive, node); the path is built here from our own tree (docs/architecture.md「页面」: 界面只传
//! 编号), so the page can't name an arbitrary path.
//!
//! ```text
//! real, Windows   show: explorer.exe /select,"C:\…"   recycle: IFileOperation (Windows' own Recycle Bin)
//! real, elsewhere unsupported
//! sandbox         show: Explorer on the fake drive's folder (Windows only)
//!                 recycle: moved to <data>\sandbox\recycle\C\<unix ms>\<rel>, never the real Recycle Bin
//! ```
//!
//! Whoever then takes the item out of the scan asks [`went_to_bin`]: in the Recycle Bin it still takes its
//! space; deleted for good, uninstalled or moved to another drive it doesn't.
//!
//! Recycle flags: `FOF_ALLOWUNDO | FOFX_RECYCLEONDELETE` recycle; `FOF_NOCONFIRMATION` skips the
//! "move to Recycle Bin?" question (the page asked already); `FOF_WANTNUKEWARNING` overrides that for
//! the one case that matters: when the item can't be recycled (too big, no Recycle Bin on the volume)
//! Windows asks before deleting it for good, and the owner saying no ends as [`Error::Cancelled`].
//! `FOF_SILENT`: no progress window; `FOFX_EARLYFAILURE`: stop at the first failure.

use crate::error::{Error, Result};
use crate::mode::Mode;
use crate::paths::Paths;
use crate::protect::Protect;
use crate::scan::labels::Labels;
use crate::scan::tree::{NodeId, Tree};
use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

#[cfg(windows)]
mod landing;

/// Items this process moved to the Recycle Bin that [`went_to_bin`] was not asked about yet, by
/// [`Place::key`]. Kept here because the Agent's cards only pass on that an item is gone.
static BINNED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Mutex::default);

fn note_binned(key: String) {
    BINNED.lock().unwrap_or_else(PoisonError::into_inner).insert(key);
}

/// Whether the item that was at `rel` is in the Recycle Bin because it was moved there from here. Answers
/// yes once per move.
pub fn went_to_bin(place: &Place, rel: &str) -> bool {
    BINNED.lock().unwrap_or_else(PoisonError::into_inner).remove(&place.key(rel))
}

/// Where a drive's items are on disk.
#[derive(Clone, Debug)]
pub struct Place {
    letter: char,
    /// Sandbox: the fake drive's root and the sandbox's recycle folder.
    sandbox: Option<(PathBuf, PathBuf)>,
}

impl Place {
    pub fn new(paths: &Paths, letter: char) -> Result<Place> {
        let sandbox = match paths.mode() {
            Mode::Real => None,
            Mode::Sandbox => {
                let root = paths.sandbox_drive_root(&letter.to_string()).ok_or(Error::NoDataDir)?;
                let bin = paths.sandbox_recycle_dir().ok_or(Error::NoDataDir)?;
                Some((root, bin.join(letter.to_ascii_uppercase().to_string())))
            }
        };
        Ok(Place { letter: letter.to_ascii_uppercase(), sandbox })
    }

    /// A real drive.
    pub fn real(letter: char) -> Place {
        Place { letter: letter.to_ascii_uppercase(), sandbox: None }
    }

    /// A drive whose root is a folder: what the sandbox's fake drives are; tests point it at a temp dir.
    /// Recycled items go to `bin`.
    pub fn rooted(letter: char, root: PathBuf, bin: PathBuf) -> Place {
        Place { letter: letter.to_ascii_uppercase(), sandbox: Some((root, bin)) }
    }

    pub fn letter(&self) -> char {
        self.letter
    }

    /// The folder standing for the drive root (sandbox / tests); `None` for a real drive.
    pub fn root(&self) -> Option<&Path> {
        self.sandbox.as_ref().map(|(r, _)| r.as_path())
    }

    /// The item's own path on disk, unchecked, as Windows compares names.
    fn key(&self, rel: &str) -> String {
        let root = self.root().map_or_else(|| format!("{}:", self.letter), |r| r.to_string_lossy().into_owned());
        let rel: Vec<&str> = rel.split('\\').filter(|c| !c.is_empty()).collect();
        format!("{root}\\{}", rel.join("\\")).to_lowercase()
    }

    /// Empties the sandbox's own Recycle Bin of this drive; nothing on a real one.
    pub fn empty_bin(&self) -> Result<()> {
        let Some((_, bin)) = &self.sandbox else { return Ok(()) };
        match std::fs::remove_dir_all(bin) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(Error::io(bin, e)),
            _ => Ok(()),
        }
    }

    /// The item at `rel` (relative to the drive root, `\`-separated) on disk. Sandbox: inside the fake
    /// drive, refused if it would resolve outside it.
    pub fn path_of(&self, rel: &str) -> Result<PathBuf> {
        let comps: Vec<&str> = rel.split('\\').filter(|c| !c.is_empty()).collect();
        for c in &comps {
            let ok = matches!(Path::new(c).components().collect::<Vec<_>>()[..], [Component::Normal(_)]);
            if !ok || c.contains(['/', ':']) {
                return Err(Error::Refused(format!("not a plain name: {c:?}")));
            }
        }
        match &self.sandbox {
            None => Ok(PathBuf::from(format!("{}:\\{}", self.letter, comps.join("\\")))),
            Some((root, _)) => {
                let mut p = root.clone();
                p.extend(&comps);
                // The folder holding it must really be inside the fake drive (no link out of it).
                if let (Some(parent), true) = (p.parent(), !comps.is_empty()) {
                    let (Ok(parent), Ok(root)) = (parent.canonicalize(), root.canonicalize()) else {
                        return Err(Error::Gone(rel.to_owned()));
                    };
                    if !parent.starts_with(&root) {
                        return Err(Error::Refused(format!("outside the sandbox drive: {}", p.display())));
                    }
                }
                Ok(p)
            }
        }
    }

    /// `rel` is where the item really is: no junction on the way, no 8.3 name, no dot at the end that Windows
    /// would drop. Another name gets past what is known about the real one (protected, private).
    pub fn is_true_path(&self, rel: &str) -> Result<bool> {
        let path = self.path_of(rel)?;
        let real = |p: &Path| p.canonicalize().map_err(|e| Error::io(p, e));
        let link = std::fs::symlink_metadata(&path).map_err(|e| Error::io(&path, e))?.file_type().is_symlink();
        // a link itself is what is meant, not its target
        let (dir, name) = rel.rsplit_once('\\').unwrap_or(("", rel));
        let (found, want) = if link { (real(&self.path_of(dir)?)?, dir) } else { (real(&path)?, rel) };
        let mut expected = real(&self.path_of("")?)?;
        expected.extend(want.split('\\').filter(|c| !c.is_empty()));
        let same = found.to_string_lossy().to_lowercase() == expected.to_string_lossy().to_lowercase();
        Ok(same && !(link && (name.contains('~') || name.ends_with(['.', ' ']))))
    }

    /// Opens Explorer with the item selected (a folder too: selected in its parent).
    pub fn show(&self, rel: &str) -> Result<()> {
        let path = self.path_of(rel)?;
        exists(&path, rel)?;
        open_explorer(&path)
    }

    /// Moves the item to the Recycle Bin (sandbox: its own). `owner`: the app window, for Windows' own
    /// prompts. Afterwards the item must be gone from disk.
    pub fn recycle(&self, rel: &str, owner: Option<isize>) -> Result<()> {
        if rel.split('\\').all(str::is_empty) {
            return Err(Error::Protected("the drive root".into()));
        }
        let path = self.path_of(rel)?;
        exists(&path, rel)?;
        match &self.sandbox {
            Some((_, bin)) => {
                let stamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis())
                    .to_string();
                let mut dest = bin.join(stamp);
                dest.extend(rel.split('\\').filter(|c| !c.is_empty()));
                if let Some(dir) = dest.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
                }
                std::fs::rename(&path, &dest).map_err(|e| Error::io(&path, e))?;
                note_binned(self.key(rel));
            }
            None => {
                let (binned, r) = recycle_real(std::slice::from_ref(&path), owner, true);
                if binned.contains(&0) {
                    note_binned(self.key(rel));
                }
                r?;
            }
        }
        match std::fs::symlink_metadata(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            _ => Err(Error::io(&path, std::io::Error::other("still there after recycling"))),
        }
    }
}

/// Moves several items to the Recycle Bin: real drives in one Windows operation (so Windows asks at most
/// once about deleting for good), sandbox items one by one into its own bin. One result per item, in
/// order: `Ok` when it is gone from disk afterwards; `Gone` if it was not there to begin with;
/// `Cancelled` when the owner said no to Windows' prompt.
pub fn recycle_many(items: &[(Place, String)], owner: Option<isize>) -> Vec<Result<()>> {
    let mut out: Vec<Option<Result<()>>> = (0..items.len()).map(|_| None).collect();
    let mut real: Vec<(usize, PathBuf)> = Vec::new();
    for (i, (place, rel)) in items.iter().enumerate() {
        if rel.split('\\').all(str::is_empty) {
            out[i] = Some(Err(Error::Protected("the drive root".into())));
            continue;
        }
        let path = match place.path_of(rel).and_then(|p| exists(&p, rel).map(|()| p)) {
            Ok(p) => p,
            Err(e) => {
                out[i] = Some(Err(e));
                continue;
            }
        };
        if place.sandbox.is_some() {
            out[i] = Some(place.recycle(rel, None));
        } else {
            real.push((i, path));
        }
    }
    if !real.is_empty() {
        let paths: Vec<PathBuf> = real.iter().map(|(_, p)| p.clone()).collect();
        let (binned, op) = recycle_real(&paths, owner, false);
        for at in binned {
            let (place, rel) = &items[real[at].0];
            note_binned(place.key(rel));
        }
        for (i, path) in real {
            let gone = matches!(std::fs::symlink_metadata(&path), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
            out[i] = Some(match (&op, gone) {
                (_, true) => Ok(()),
                (Err(Error::Cancelled), false) => Err(Error::Cancelled),
                (Err(e), false) => Err(Error::io(&path, std::io::Error::other(e.to_string()))),
                (Ok(()), false) => Err(Error::io(&path, std::io::Error::other("still there after recycling"))),
            });
        }
    }
    out.into_iter().map(|r| r.unwrap_or_else(|| Err(Error::Refused("not handled".into())))).collect()
}

/// The page's item, checked for a recycle or a show: not in or holding a privacy folder.
fn not_private(tree: &Tree, labels: &Labels, id: NodeId) -> Result<()> {
    if labels.private(id) || labels.holds_private(id) {
        return Err(Error::Refused(format!("{} is or holds a privacy folder", tree.path(id))));
    }
    Ok(())
}

/// The Recycle Bin in Explorer (a TRASH card's BIN); sandbox: its own recycle folder.
pub fn open_bin(paths: &Paths) -> Result<()> {
    match paths.mode() {
        Mode::Real => {
            #[cfg(windows)]
            {
                win::open_uri("shell:RecycleBinFolder")
            }
            #[cfg(not(windows))]
            {
                Err(Error::Unsupported("the Recycle Bin is Windows only".into()))
            }
        }
        Mode::Sandbox => {
            let bin = paths.sandbox_recycle_dir().ok_or(Error::NoDataDir)?;
            std::fs::create_dir_all(&bin).map_err(|e| Error::io(&bin, e))?;
            #[cfg(windows)]
            {
                win::open_uri(&bin.display().to_string())
            }
            #[cfg(not(windows))]
            {
                Err(Error::Unsupported(format!("opening {} needs Windows Explorer", bin.display())))
            }
        }
    }
}

/// A web page in the default browser; http(s) only.
pub fn open_web(url: &str) -> Result<()> {
    let Some(url) = crate::agent::web::page_url(url) else {
        return Err(Error::Refused("not a web address".into()));
    };
    #[cfg(windows)]
    {
        win::open_uri(url.as_str())
    }
    #[cfg(not(windows))]
    {
        Err(Error::Unsupported(format!("opening {url} needs Windows")))
    }
}

/// The Windows folder picker (owner = the app window); `None` when cancelled, and off Windows.
pub fn pick_folder(owner: Option<isize>) -> Result<Option<PathBuf>> {
    #[cfg(windows)]
    {
        win::pick_folder(owner)
    }
    #[cfg(not(windows))]
    {
        let _ = owner;
        Ok(None)
    }
}

/// A picked folder as the app names it: a folder inside a sandbox drive becomes its drive path
/// (`<data>\sandbox\drives\C\Users\me\Documents` → `C:\Users\me\Documents`); others stay as they are.
pub fn logical_folder(paths: &Paths, picked: &Path) -> String {
    if let Some(drives) = paths.sandbox_drives_dir() {
        let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
        if let Ok(rest) = canon(picked).strip_prefix(canon(&drives)) {
            let mut comps = rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
            if let Some(letter) = comps.next().filter(|l| l.len() == 1) {
                let tail: Vec<String> = comps.collect();
                return format!("{}:\\{}", letter.to_ascii_uppercase(), tail.join("\\"));
            }
        }
    }
    shell_path(picked)
}

/// `Gone` if nothing is at `path`.
fn exists(path: &Path, rel: &str) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::Gone(rel.to_owned())),
        Err(e) => Err(Error::io(path, e)),
    }
}

/// The page's item, checked for a recycle: in the tree, not removed, not protected (the label or the
/// single-path rule, whichever says so), not in or holding a privacy folder. Returns its path relative
/// to the drive root.
pub fn recyclable(tree: &Tree, labels: &Labels, protect: &Protect, id: NodeId) -> Result<String> {
    crate::scan::query::check(tree, id)?;
    let rel = tree.path(id);
    if id == 0 || labels.lock(id) || protect.is_protected(&rel) {
        return Err(Error::Protected(rel));
    }
    not_private(tree, labels, id)?;
    Ok(rel)
}

/// `explorer.exe`'s argument: `/select,"<path>"` (one raw argument: Explorer parses it itself).
#[cfg(any(windows, test))]
fn explorer_arg(path: &Path) -> String {
    format!("/select,\"{}\"", shell_path(path))
}

/// The path as the Shell parses it: Explorer and `SHCreateItemFromParsingName` reject the `\\?\` prefix
/// ("The parameter is incorrect"); `\\?\UNC\server\share` becomes `\\server\share`.
pub fn shell_path(path: &Path) -> String {
    let p = path.to_string_lossy();
    if let Some(unc) = p.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        p.strip_prefix(r"\\?\").unwrap_or(&p).to_owned()
    }
}

#[cfg(windows)]
fn open_explorer(path: &Path) -> Result<()> {
    use std::os::windows::process::CommandExt;
    // Explorer's exit code means nothing (often 1): it is not waited for.
    std::process::Command::new("explorer.exe")
        .raw_arg(explorer_arg(path))
        .spawn()
        .map(drop)
        .map_err(|e| Error::io("explorer.exe", e))
}

#[cfg(not(windows))]
fn open_explorer(path: &Path) -> Result<()> {
    Err(Error::Unsupported(format!("showing {} needs Windows Explorer", path.display())))
}

/// Recycles `paths` in one Windows operation; which of them are in the Recycle Bin now (the others are still
/// there, or were deleted for good after Windows asked), and how it ended. `early`: stop at the first failure.
fn recycle_real(paths: &[PathBuf], owner: Option<isize>, early: bool) -> (Vec<usize>, Result<()>) {
    #[cfg(windows)]
    {
        win::recycle(paths, owner, early)
    }
    #[cfg(not(windows))]
    {
        let _ = (owner, early);
        let why = format!("the Recycle Bin is Windows only ({} items)", paths.len());
        (Vec::new(), Err(Error::Unsupported(why)))
    }
}

#[cfg(windows)]
pub mod win {
    use super::landing::{sink, Landed};
    use crate::error::{Error, Result};
    use crate::win::to_wide;
    use std::path::PathBuf;
    use std::sync::PoisonError;
    use windows::core::{HRESULT, PCWSTR};
    use windows::Win32::Foundation::{ERROR_CANCELLED, HWND};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
        COINIT_DISABLE_OLE1DDE,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, FileOperation, IFileOpenDialog, IFileOperation, IShellItem, SHCreateItemFromParsingName,
        ShellExecuteW, COPYENGINE_E_USER_CANCELLED, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FOFX_SHOWELEVATIONPROMPT,
        FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_SILENT, FOF_WANTNUKEWARNING, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST,
        FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    /// Recycles all `paths` in one `IFileOperation`, on a thread of its own (COM, single-threaded apartment):
    /// the ones now in the Recycle Bin, and how it ended. `early`: stop at the first failure; without it one bad
    /// item doesn't keep the rest. The caller checks each path afterwards.
    pub fn recycle(paths: &[PathBuf], owner: Option<isize>, early: bool) -> (Vec<usize>, Result<()>) {
        let paths = paths.to_vec();
        let binned = Landed::default();
        let seen = binned.clone();
        let r = sta("recycle", move || recycle_sta(&paths, owner, early, &seen));
        let binned = std::mem::take(&mut *binned.lock().unwrap_or_else(PoisonError::into_inner));
        (binned, r)
    }

    /// Runs `f` on a thread of its own with COM initialised single-threaded.
    pub(crate) fn sta<T: Send + 'static>(name: &str, f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
        let label = name.to_owned();
        std::thread::Builder::new()
            .name(label.clone())
            .spawn(move || {
                // SAFETY: a fresh thread; uninitialised by `Com` when it returns.
                unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }
                    .ok()
                    .map_err(|e| com("CoInitializeEx", e))?;
                let _com = Com;
                f()
            })
            .map_err(|e| Error::io("COM thread", e))?
            .join()
            .unwrap_or_else(|_| Err(Error::Refused(format!("the {label} thread panicked"))))
    }

    /// The folder picker (`IFileOpenDialog` with `FOS_PICKFOLDERS`); `None` when cancelled.
    pub fn pick_folder(owner: Option<isize>) -> Result<Option<PathBuf>> {
        sta("pick folder", move || {
            // SAFETY: COM is initialised on this thread; the returned name is freed once copied.
            unsafe {
                let dlg: IFileOpenDialog =
                    CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).map_err(|e| com("IFileOpenDialog", e))?;
                let opts = dlg.GetOptions().map_err(|e| com("GetOptions", e))?;
                dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
                    .map_err(|e| com("SetOptions", e))?;
                let hwnd = owner.map(|h| HWND(h as *mut _));
                match dlg.Show(hwnd) {
                    Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => return Ok(None),
                    Err(e) => return Err(com("Show", e)),
                    Ok(()) => {}
                }
                let item = dlg.GetResult().map_err(|e| com("GetResult", e))?;
                let name = item.GetDisplayName(SIGDN_FILESYSPATH).map_err(|e| com("GetDisplayName", e))?;
                let path = name.to_string().map_err(|e| Error::Refused(format!("folder name: {e}")));
                CoTaskMemFree(Some(name.0 as *const _));
                Ok(Some(PathBuf::from(path?)))
            }
        })
    }

    /// Opens a URI with its handler (`ms-settings:…`, `https://…`).
    pub fn open_uri(uri: &str) -> Result<()> {
        let (verb, target) = (to_wide("open"), to_wide(uri));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        let h =
            unsafe { ShellExecuteW(None, PCWSTR(verb.as_ptr()), PCWSTR(target.as_ptr()), None, None, SW_SHOWNORMAL) };
        // ShellExecute reports success as a value above 32.
        if h.0 as isize > 32 {
            Ok(())
        } else {
            Err(Error::io(uri, std::io::Error::other(format!("ShellExecute failed ({})", h.0 as isize))))
        }
    }

    struct Com;

    impl Drop for Com {
        fn drop(&mut self) {
            // SAFETY: paired with the successful CoInitializeEx on this thread.
            unsafe { CoUninitialize() };
        }
    }

    fn com(what: &str, e: windows::core::Error) -> Error {
        Error::Io { path: what.into(), source: std::io::Error::other(e.message()) }
    }

    /// On a COM (STA) thread. `binned`: gets the indexes of the items that land in the Recycle Bin.
    fn recycle_sta(paths: &[PathBuf], owner: Option<isize>, early: bool, binned: &Landed) -> Result<()> {
        let path = paths.first().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        // SAFETY: COM is initialised on this thread; each wide string is NUL-terminated and outlives its call.
        unsafe {
            let op: IFileOperation =
                CoCreateInstance(&FileOperation, None, CLSCTX_ALL).map_err(|e| com("IFileOperation", e))?;
            // FOFX_SHOWELEVATIONPROMPT: what only an administrator may move (an uninstalled app's folder in
            // Program Files) makes Windows ask, instead of failing because of FOF_SILENT
            let mut flags = FOF_ALLOWUNDO
                | FOF_NOCONFIRMATION
                | FOF_WANTNUKEWARNING
                | FOF_SILENT
                | FOFX_RECYCLEONDELETE
                | FOFX_SHOWELEVATIONPROMPT;
            if early {
                flags |= FOFX_EARLYFAILURE;
            }
            op.SetOperationFlags(flags).map_err(|e| com("SetOperationFlags", e))?;
            if let Some(h) = owner {
                op.SetOwnerWindow(HWND(h as *mut _)).map_err(|e| com("SetOwnerWindow", e))?;
            }
            for (at, p) in paths.iter().enumerate() {
                let w = to_wide(super::shell_path(p));
                let item: IShellItem =
                    SHCreateItemFromParsingName(PCWSTR(w.as_ptr()), None).map_err(|e| com(&p.to_string_lossy(), e))?;
                op.DeleteItem(&item, &sink(at, binned.clone())).map_err(|e| com("DeleteItem", e))?;
            }
            let done = op.PerformOperations();
            let aborted = op.GetAnyOperationsAborted().map(|b| b.as_bool()).unwrap_or(false);
            match done {
                Err(e)
                    if e.code() == COPYENGINE_E_USER_CANCELLED
                        || e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) =>
                {
                    Err(Error::Cancelled)
                }
                Err(e) => Err(com(&path, e)),
                Ok(()) if aborted => Err(Error::Cancelled),
                Ok(()) => Ok(()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn explorer_argument() {
        assert_eq!(
            explorer_arg(Path::new(r"C:\Users\me\My Files\a b.iso")),
            r#"/select,"C:\Users\me\My Files\a b.iso""#
        );
        assert_eq!(explorer_arg(Path::new(r"\\?\C:\x")), r#"/select,"C:\x""#);
        assert_eq!(shell_path(Path::new(r"\\?\UNC\srv\share\a")), r"\\srv\share\a");
    }

    #[test]
    fn real_paths_are_built_from_the_letter() {
        let t = TempDir::new("act-real");
        let p = Place::new(&Paths::at(t.path(), Mode::Real), 'c').unwrap();
        assert_eq!(p.path_of(r"Users\me").unwrap(), PathBuf::from(r"C:\Users\me"));
        assert_eq!(p.path_of("").unwrap(), PathBuf::from(r"C:\"));
        for bad in [r"Users\..\Windows", r"a\.\b", r"x\C:y", "a/b"] {
            assert_eq!(p.path_of(bad).unwrap_err().code(), "refused", "{bad}");
        }
        assert_eq!(p.recycle("", None).unwrap_err().code(), "protected");
        #[cfg(not(windows))]
        {
            // off Windows nothing real is touched: the path doesn't exist here, or the action is unsupported
            let code = p.recycle(r"Users\me", None).unwrap_err().code();
            assert!(matches!(code, "gone" | "unsupported"), "{code}");
        }
    }

    fn sandbox(t: &TempDir) -> (Paths, Place, PathBuf) {
        let paths = Paths::at(t.path(), Mode::Sandbox);
        let root = paths.sandbox_drive_root("C").unwrap();
        crate::sandbox::materialise(&paths, &root, crate::sandbox::DEFAULT_SCALE).unwrap();
        let place = Place::new(&paths, 'C').unwrap();
        (paths, place, root)
    }

    #[test]
    fn sandbox_recycle_moves_into_its_own_bin() {
        let t = TempDir::new("act-sbx");
        let (paths, place, root) = sandbox(&t);
        let rel = r"Users\me\Downloads\ubuntu-26.04-desktop-amd64.iso";
        let src = place.path_of(rel).unwrap();
        assert!(src.starts_with(&root) && src.is_file());
        place.recycle(rel, None).unwrap();
        assert!(!src.exists());
        let bin = paths.sandbox_recycle_dir().unwrap().join("C");
        let stamp = std::fs::read_dir(&bin).unwrap().next().unwrap().unwrap().path();
        assert!(stamp.join("Users").join("me").join("Downloads").join("ubuntu-26.04-desktop-amd64.iso").is_file());
        assert!(went_to_bin(&place, &rel.to_uppercase()), "as Windows compares names");
        assert!(!went_to_bin(&place, rel), "told once");
        assert!(!went_to_bin(&place, r"Users\me\Documents"));
        // a folder too
        place.recycle(r"Users\me\Projects\weather-cli\node_modules", None).unwrap();
        assert!(!root.join("Users").join("me").join("Projects").join("weather-cli").join("node_modules").exists());
        // again: gone
        assert_eq!(place.recycle(rel, None).unwrap_err().code(), "gone");
        assert_eq!(place.show(rel).unwrap_err().code(), "gone");
        assert_eq!(place.path_of(r"no\such\thing").unwrap_err().code(), "gone");
    }

    #[cfg(windows)]
    #[test]
    fn only_the_true_path_will_do() {
        let t = TempDir::new("true-path");
        let root = t.path().join("C");
        std::fs::create_dir_all(root.join(r"diary\2026")).unwrap();
        let mut cmd = std::process::Command::new("cmd");
        let link = cmd.args(["/c", "mklink", "/J"]);
        assert!(link.arg(root.join("notes")).arg(root.join("diary")).output().unwrap().status.success());
        let p = Place::rooted('C', root, t.path().join("bin"));
        assert!(p.is_true_path(r"DIARY\2026").unwrap() && p.is_true_path("notes").unwrap());
        assert!(!p.is_true_path(r"notes\2026").unwrap() && p.is_true_path(r"diary\none").is_err());
        // Windows drops the dot
        assert!(!p.is_true_path("diary.").unwrap_or(false));
    }

    #[cfg(unix)]
    #[test]
    fn sandbox_refuses_a_link_out_of_the_drive() {
        let t = TempDir::new("act-link");
        let (_, place, root) = sandbox(&t);
        let outside = t.path().join("precious");
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.txt"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, root.join("Users").join("link")).unwrap();
        assert_eq!(place.recycle(r"Users\link\keep.txt", None).unwrap_err().code(), "refused");
        assert!(outside.join("keep.txt").exists());
        // the link itself is an item of the drive: recycling moves the link, not what it points to
        place.recycle(r"Users\link", None).unwrap();
        assert!(outside.join("keep.txt").exists());
    }

    #[test]
    fn protected_items_are_refused() {
        let t = crate::scan::labels::tests::tree_of(&[
            r"Windows\x.dll",
            r"Users\me\Downloads\a.iso",
            r"Users\me\NTUSER.DAT",
        ]);
        let p = Protect::base();
        let l = Labels::compute(&t, &p);
        for path in ["Windows", r"Windows\x.dll", "Users", r"Users\me", r"Users\me\NTUSER.DAT"] {
            assert_eq!(recyclable(&t, &l, &p, t.find(path).unwrap()).unwrap_err().code(), "protected", "{path}");
        }
        assert_eq!(recyclable(&t, &l, &p, 0).unwrap_err().code(), "protected");
        let iso = t.find(r"Users\me\Downloads\a.iso").unwrap();
        assert_eq!(recyclable(&t, &l, &p, iso).unwrap(), r"Users\me\Downloads\a.iso");
        // the single-path rule is checked too, even if the labels were computed without it
        let paths = Paths::at(r"C:\Users\me\Downloads", Mode::Real);
        let with_data = Protect::for_drive(&paths, "C:");
        assert_eq!(recyclable(&t, &l, &with_data, iso).unwrap_err().code(), "protected");
        let mut t2 = t.clone();
        t2.remove(iso).unwrap();
        assert_eq!(recyclable(&t2, &l, &p, iso).unwrap_err().code(), "gone");
    }

    /// Windows CI: a file and a folder in a temp dir go through the real IFileOperation and land in the
    /// Recycle Bin. Guarded by a timeout: a Windows prompt nobody answers must fail the test, not hang CI.
    #[cfg(windows)]
    #[test]
    fn real_recycle_bin() {
        use windows::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
        let t = TempDir::new("act-win");
        let file = t.path().join("dj-recycle-test.txt");
        std::fs::write(&file, b"devjanitor").unwrap();
        let dir = t.path().join("dj-recycle-dir");
        std::fs::create_dir_all(dir.join("inner")).unwrap();
        std::fs::write(dir.join("inner").join("x.bin"), vec![7u8; 10_000]).unwrap();

        let root: Vec<u16> = {
            use std::os::windows::ffi::OsStrExt;
            let r = t.path().components().next().unwrap().as_os_str().to_owned();
            let mut r = r.encode_wide().collect::<Vec<_>>();
            r.extend("\\".encode_utf16());
            r.push(0);
            r
        };
        let count = || {
            let mut info = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
            // SAFETY: `root` is NUL-terminated; `info` is sized.
            unsafe { SHQueryRecycleBinW(windows::core::PCWSTR(root.as_ptr()), &raw mut info) }
                .ok()
                .map(|()| info.i64NumItems)
        };
        let before = count();
        for p in [file.clone(), dir.clone()] {
            let (tx, rx) = std::sync::mpsc::channel();
            let q = p.clone();
            std::thread::spawn(move || {
                let _ = tx.send(win::recycle(&[q], None, true));
            });
            let (binned, r) =
                rx.recv_timeout(std::time::Duration::from_secs(60)).expect("IFileOperation did not return (a prompt?)");
            r.unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            assert!(!p.exists(), "{} still there", p.display());
            if before.is_some() {
                assert_eq!(binned, [0], "{} is in the Recycle Bin", p.display());
            }
        }
        if let (Some(b), Some(a)) = (before, count()) {
            assert!(a >= b + 2, "Recycle Bin items {b} → {a}");
        }
    }
}
