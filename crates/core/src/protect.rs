//! Protected places (docs/requirements.md「安全」): the one place the rule lives. A protected item is
//! never recycled or cleaned; it can still be looked at.
//!
//! Paths here are relative to a drive root, `\`-separated, matched case-insensitively. A node is
//! protected if its path
//! - matches a pattern ([`Lock::Exact`] patterns: only the place itself),
//! - sits below a [`Lock::Tree`] pattern, or
//! - contains a pattern instance (a folder above a protected place can't be recycled either: e.g.
//!   `Users\me\AppData` holds `Users\me\AppData\Roaming\Microsoft\Protect`).
//!
//! The drive root, `Users` and `Users\*` are exact: everything below them is not protected just for
//! being there (they are protected anyway by containing other patterns).
//!
//! [`Protect::is_protected`] checks one path (item_recycle's authoritative check);
//! `scan::labels` applies the same patterns to a whole tree in one pass, through the same [`Matcher`].

use crate::mode::Mode;
use crate::paths::Paths;
use std::sync::OnceLock;

/// One path component of a pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Seg {
    /// `*`: any name.
    Any,
    /// A name (ASCII-case-insensitive).
    Name(Box<str>),
    /// `abc*`: names starting with `abc`.
    Prefix(Box<str>),
}

impl Seg {
    fn parse(s: &str) -> Seg {
        if s == "*" {
            Seg::Any
        } else if let Some(p) = s.strip_suffix('*') {
            Seg::Prefix(p.into())
        } else {
            Seg::Name(s.into())
        }
    }

    #[inline]
    pub(crate) fn matches(&self, name: &str) -> bool {
        match self {
            Seg::Any => true,
            Seg::Name(n) => name.eq_ignore_ascii_case(n),
            Seg::Prefix(p) => name.len() >= p.len() && name.as_bytes()[..p.len()].eq_ignore_ascii_case(p.as_bytes()),
        }
    }
}

/// What a fully matched pattern does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Act {
    Lock(Lock),
    /// A category for the place and everything below it (`scan::labels`); index into `CATS`.
    Cat(u8),
    /// `.vhdx` files below are dev (Docker / WSL virtual disks), whatever the place's category.
    VhdxDev,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lock {
    /// The place itself.
    Exact,
    /// The place and everything below it.
    Tree,
}

/// A pattern anchored at the drive root.
#[derive(Clone, Debug)]
pub(crate) struct Pat {
    pub segs: Vec<Seg>,
    pub act: Act,
}

impl Pat {
    pub(crate) fn new(path: &str, act: Act) -> Pat {
        Pat { segs: path.split('\\').filter(|s| !s.is_empty()).map(Seg::parse).collect(), act }
    }
}

/// Protected patterns (relative to the drive root). Exact: the place only; the rest: whole subtrees.
const EXACT: &[&str] = &["Users", r"Users\*"];
const TREES: &[&str] = &[
    "Windows",
    "Program Files",
    "Program Files (x86)",
    r"ProgramData\Microsoft",
    r"Users\*\NTUSER.DAT*",
    r"Users\*\AppData\Roaming\Microsoft\Credentials",
    r"Users\*\AppData\Roaming\Microsoft\Protect",
    r"Users\*\AppData\Roaming\Microsoft\SystemCertificates",
    r"Users\*\AppData\Roaming\Microsoft\Crypto",
    r"Users\*\AppData\Roaming\Microsoft\Vault",
    r"Users\*\AppData\Local\Microsoft\Credentials",
    r"Users\*\AppData\Local\Microsoft\Vault",
    "System Volume Information",
    "Recovery",
    "Boot",
    "bootmgr",
    "pagefile.sys",
    "hiberfil.sys",
    "swapfile.sys",
    // NTFS metadata ($MFT, $LogFile, $Extend …) and $Recycle.Bin, $WinREAgent …
    "$*",
];

/// The protected places of one drive.
#[derive(Clone, Debug)]
pub struct Protect {
    pats: Vec<Pat>,
}

impl Protect {
    /// The fixed rules (no data dir).
    pub fn base() -> Protect {
        let mut pats: Vec<Pat> = EXACT.iter().map(|p| Pat::new(p, Act::Lock(Lock::Exact))).collect();
        pats.extend(TREES.iter().map(|p| Pat::new(p, Act::Lock(Lock::Tree))));
        Protect { pats }
    }

    /// The rules for drive `letter` (`C`, `C:`): the fixed ones, plus DevJanitor's own data dir and installed
    /// program when they are on that drive. In sandbox mode the scanned drive is the fake one inside the data dir, which holds
    /// no data dir of its own: nothing is added (the fake drive as a whole is not locked).
    pub fn for_drive(paths: &Paths, letter: &str) -> Protect {
        let mut p = Protect::base();
        if paths.mode() == Mode::Real {
            let own = std::iter::once(paths.data_dir()).chain(paths.program_dir());
            for rel in own.filter_map(|d| rel_on_drive(&d.to_string_lossy(), letter)) {
                if !rel.is_empty() {
                    p.pats.push(Pat::new(&rel, Act::Lock(Lock::Tree)));
                }
            }
        }
        p
    }

    pub(crate) fn patterns(&self) -> &[Pat] {
        &self.pats
    }

    /// `rel`: relative to the drive root, `\` or `/` separated; `""` is the root (protected).
    pub fn is_protected(&self, rel: &str) -> bool {
        let m = Matcher::new(self.pats.clone(), &[]);
        m.path_locked(rel)
    }
}

/// [`Protect::base`]`.is_protected(rel)`: the fixed rules, without a data dir.
pub fn is_protected(rel: &str) -> bool {
    static M: OnceLock<Matcher> = OnceLock::new();
    M.get_or_init(|| Matcher::new(Protect::base().pats, &[])).path_locked(rel)
}

/// `C:\Users\me\x` (or `\\?\C:\…`) on drive `C` → `Users\me\x`; another drive or no drive → `None`.
pub fn rel_on_drive(full: &str, letter: &str) -> Option<String> {
    let full = full.strip_prefix(r"\\?\").unwrap_or(full);
    let want = letter.trim_end_matches([':', '\\', '/']);
    let (drive, rest) = full.split_once(':')?;
    if !drive.eq_ignore_ascii_case(want) || drive.len() != 1 {
        return None;
    }
    let rest = rest.trim_start_matches(['\\', '/']).trim_end_matches(['\\', '/']);
    Some(rest.replace('/', "\\"))
}

/// A partial match: pattern `pat` has its first `pos` segments matched by the path so far.
pub(crate) type Partial = (u16, u8);

/// What one path component did.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Step {
    /// The first (table order) category pattern that ends here.
    pub cat: Option<u8>,
    /// A protected place ends here (exact or tree).
    pub lock_here: bool,
    /// A protected subtree starts here.
    pub lock_tree: bool,
    /// A protected pattern continues below: this node contains a protected place.
    pub lock_below: bool,
    pub vhdx: bool,
    /// A name rule (anywhere) matched.
    pub any_cat: Option<u8>,
}

/// Root-anchored patterns, plus single-name rules that match at any depth (`node_modules`).
#[derive(Clone, Debug)]
pub(crate) struct Matcher {
    pats: Vec<Pat>,
    /// (name, cat)
    anywhere: Vec<(Seg, u8)>,
    /// Partials before the root's children: every pattern at position 0.
    start: Vec<Partial>,
    /// The empty path (the drive root) is itself a protected place.
    root_locked: bool,
}

impl Matcher {
    pub(crate) fn new(pats: Vec<Pat>, anywhere: &[(&str, u8)]) -> Matcher {
        assert!(pats.len() < u16::MAX as usize && pats.iter().all(|p| p.segs.len() < u8::MAX as usize));
        let start = (0..pats.len()).filter(|&i| !pats[i].segs.is_empty()).map(|i| (i as u16, 0)).collect();
        let anywhere = anywhere.iter().map(|&(n, c)| (Seg::parse(n), c)).collect();
        Matcher { pats, anywhere, start, root_locked: true }
    }

    pub(crate) fn start(&self) -> &[Partial] {
        &self.start
    }

    pub(crate) fn root_locked(&self) -> bool {
        self.root_locked
    }

    /// Advances `partials` (of the parent) over child `name`; continuing partials go to `out`.
    #[inline]
    pub(crate) fn step(&self, partials: &[Partial], name: &str, with_anywhere: bool, out: &mut Vec<Partial>) -> Step {
        let mut st = Step::default();
        for &(pi, pos) in partials {
            let pat = &self.pats[pi as usize];
            if !pat.segs[pos as usize].matches(name) {
                continue;
            }
            if pos as usize + 1 < pat.segs.len() {
                out.push((pi, pos + 1));
                if matches!(pat.act, Act::Lock(_)) {
                    st.lock_below = true;
                }
                continue;
            }
            match pat.act {
                Act::Lock(l) => {
                    st.lock_here = true;
                    st.lock_tree |= l == Lock::Tree;
                }
                Act::Cat(c) => {
                    st.cat.get_or_insert(c);
                }
                Act::VhdxDev => st.vhdx = true,
            }
        }
        if with_anywhere {
            st.any_cat = self.anywhere.iter().find(|(s, _)| s.matches(name)).map(|&(_, c)| c);
        }
        st
    }

    /// Lock state of one relative path, by the same steps the tree pass takes.
    pub(crate) fn path_locked(&self, rel: &str) -> bool {
        let comps: Vec<&str> = rel.split(['\\', '/']).filter(|c| !c.is_empty()).collect();
        if comps.is_empty() {
            return self.root_locked;
        }
        let mut cur: Vec<Partial> = self.start.clone();
        let mut next = Vec::new();
        for (i, c) in comps.iter().enumerate() {
            next.clear();
            let st = self.step(&cur, c, false, &mut next);
            if st.lock_tree {
                return true;
            }
            if i + 1 == comps.len() {
                return st.lock_here || st.lock_below;
            }
            std::mem::swap(&mut cur, &mut next);
        }
        unreachable!("returns at the last component")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_rules() {
        for p in [
            "",
            "Windows",
            r"windows\System32\drivers\etc\hosts",
            "Program Files",
            r"PROGRAM FILES (X86)\Steam",
            "ProgramData",
            r"ProgramData\Microsoft\Windows",
            "Users",
            r"Users\me",
            r"Users\me\NTUSER.DAT",
            r"Users\me\ntuser.dat.LOG1",
            r"Users\me\AppData",
            r"Users\me\AppData\Roaming",
            r"Users\me\AppData\Roaming\Microsoft",
            r"Users\me\AppData\Roaming\Microsoft\Protect\S-1-5\key",
            r"Users\me\AppData\Local\Microsoft\Vault",
            r"Users\me\AppData\Local",
            "System Volume Information",
            "Recovery",
            r"Boot\BCD",
            "bootmgr",
            "pagefile.sys",
            "hiberfil.sys",
            "swapfile.sys",
            "$MFT",
            r"$Extend\$UsnJrnl",
            r"$Recycle.Bin\S-1-5-21\$R1.iso",
            "/Windows/Temp",
        ] {
            assert!(is_protected(p), "{p:?} should be protected");
        }
        for p in [
            r"Users\me\Downloads",
            r"Users\me\Downloads\x.iso",
            r"Users\me\AppData\Local\Temp",
            r"Users\me\AppData\Roaming\Code",
            r"Users\me\AppData\Roaming\Microsoft\Windows\Recent",
            r"Users\me\AppData\Local\Microsoft\Edge",
            r"ProgramData\Package Cache",
            r"ProgramData\Docker",
            r"Users\Public\Videos",
            "Projects",
            r"Projects\Windows",
            "pagefile.sys.bak",
            "Bootstrap",
        ] {
            assert!(!is_protected(p), "{p:?} should not be protected");
        }
        // NTUSER.DAT* is a prefix pattern: its backups are protected too
        assert!(is_protected(r"Users\me\NTUSER.DAT.bak\x"));
    }

    #[test]
    fn data_dir_on_its_drive() {
        let real = Paths::at(r"C:\Users\me\AppData\Local\com.elenskye.devjanitor", Mode::Real)
            .with_program_dir(r"C:\Users\me\AppData\Local\DevJanitor");
        let c = Protect::for_drive(&real, "C:");
        assert!(c.is_protected(r"Users\me\AppData\Local\com.elenskye.devjanitor"));
        assert!(c.is_protected(r"users\ME\appdata\local\COM.elenskye.devjanitor\scan.db"));
        assert!(c.is_protected(r"Users\me\AppData\Local\DevJanitor\devjanitor.exe"), "the installed program");
        assert!(!c.is_protected(r"Users\me\AppData\Local\DevJanitorX"));
        assert!(!c.is_protected(r"Users\me\AppData\Local\Temp"));
        let d = Protect::for_drive(&real, "D");
        assert!(!d.is_protected(r"Users\me\AppData\Local\DevJanitor\x"));
        assert!(!c.is_protected(r"Data\DevJanitor"));

        let elsewhere = Paths::at(r"D:\Apps\DJ", Mode::Real);
        assert!(Protect::for_drive(&elsewhere, "D:").is_protected(r"Apps\DJ\app.db"));
        assert!(Protect::for_drive(&elsewhere, "D:").is_protected("Apps"), "contains it");
        assert!(!Protect::for_drive(&elsewhere, "D:").is_protected("Games"));

        // sandbox: the data dir holds the fake drive; nothing extra is locked on it
        let sb = Paths::at(r"C:\Users\me\AppData\Local\DevJanitor", Mode::Sandbox);
        let p = Protect::for_drive(&sb, "C:");
        assert_eq!(p.patterns().len(), Protect::base().patterns().len());
    }

    #[test]
    fn drive_relative_paths() {
        assert_eq!(rel_on_drive(r"C:\Users\me", "C:").as_deref(), Some(r"Users\me"));
        assert_eq!(rel_on_drive(r"\\?\c:\Users\me\", "C").as_deref(), Some(r"Users\me"));
        assert_eq!(rel_on_drive(r"C:\", "C:").as_deref(), Some(""));
        assert_eq!(rel_on_drive(r"D:\x", "C:"), None);
        assert_eq!(rel_on_drive("/home/me/.local/share/DevJanitor", "C:"), None);
    }
}
