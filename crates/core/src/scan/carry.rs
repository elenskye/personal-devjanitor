//! Where the DISK page was, moved onto a new scan of the same drive (`scan_carry`). Node ids change with every
//! scan: each old id becomes its path in the old tree, and that path is looked up in the new one.

use super::labels::Labels;
use super::query::open_children;
use super::tree::{cmp_ci, NodeId, Tree};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// What the page holds of a drive, in node ids.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Place {
    /// The folder drilled into; 0 = the drive.
    pub root: NodeId,
    pub sel: Option<NodeId>,
    /// Folders open in the tree.
    pub expanded: Vec<NodeId>,
}

/// `at` (ids of `old`) in ids of `new`. A drilled folder that is gone gives its nearest ancestor still there; a
/// gone selection or open folder is dropped. Nothing below a privacy folder is looked at or returned, and one
/// can't be drilled into (it is shown closed).
pub fn carry(old: &Tree, new: &Tree, labels: &Labels, at: &Place) -> Place {
    let is_open = |id: NodeId| id == 0 || (new.node(id).is_dir && !labels.private(id));
    let same = |id: NodeId| match walk(old, new, labels, id) {
        (to, true) => Some(to),
        _ => None,
    };
    let mut root = walk(old, new, labels, at.root).0;
    while !is_open(root) {
        root = new.node(root).parent;
    }
    Place {
        root,
        sel: at.sel.and_then(same),
        expanded: at.expanded.iter().filter_map(|&id| same(id)).filter(|&id| is_open(id)).collect(),
    }
}

/// The node of `new` at `id`'s path, or as deep as that path still goes; whether it is all of it.
fn walk(old: &Tree, new: &Tree, labels: &Labels, id: NodeId) -> (NodeId, bool) {
    if id as usize >= old.len() {
        return (0, false);
    }
    let mut names = Vec::new();
    let mut cur = id;
    while cur != 0 && names.len() <= old.len() {
        names.push(old.name(cur));
        cur = old.node(cur).parent;
    }
    let mut at: NodeId = 0;
    for name in names.iter().rev() {
        let kids = open_children(new, labels, at);
        match kids.iter().find(|&&c| cmp_ci(new.name(c), name) == Ordering::Equal) {
            Some(&c) => at = c,
            None => return (at, false),
        }
    }
    (at, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protect::Protect;
    use crate::scan::{attr, Entry, Source};

    /// Folders end in `\`; parents are made as needed. Ids follow the order given.
    fn tree(paths: &[&str]) -> Tree {
        let mut entries: Vec<Entry> = Vec::new();
        let mut ids: Vec<(String, u64)> = vec![(String::new(), 0)];
        let mut add = |rel: &str, dir: bool| {
            if ids.iter().any(|(p, _)| p == rel) {
                return;
            }
            let (up, name) = rel.rsplit_once('\\').unwrap_or(("", rel));
            let id = ids.len() as u64;
            let parent = ids.iter().find(|(p, _)| p == up).map_or(0, |x| x.1);
            ids.push((rel.to_owned(), id));
            entries.push(Entry {
                id,
                parent,
                name: name.into(),
                is_dir: dir,
                len: 10,
                alloc: if dir { 0 } else { 10 },
                modified: 0,
                attrs: if dir { attr::DIRECTORY } else { 0 },
                file_key: None,
            });
        };
        for p in paths {
            let (rel, dir) = p.strip_suffix('\\').map_or((*p, false), |r| (r, true));
            for (i, _) in rel.match_indices('\\') {
                add(&rel[..i], true);
            }
            add(rel, dir);
        }
        Tree::build(Source::Walk, 0, entries, None)
    }

    fn labels(t: &Tree, private: &str) -> Labels {
        let mut l = Labels::compute(t, &Protect::base());
        l.mark_private(t, &[private.to_owned()]);
        l
    }

    const OLD: [&str; 6] = [
        r"Users\me\Projects\app\target\a.o",
        r"Users\me\Projects\web\x.js",
        r"Users\me\Diary\2026\may.txt",
        r"x\",
        r"z.bin",
        r"Users\me\pic.jpg",
    ];

    #[test]
    fn a_place_moves_by_path() {
        let old = tree(&OLD);
        let new = tree(&[
            "new.bin",
            r"USERS\me\projects\web\x.js",
            r"USERS\me\projects\app\src\",
            r"USERS\me\Diary\2026\may.txt",
        ]);
        let l = labels(&new, r"users\me\diary");
        let id = |p: &str| old.find(p).unwrap();
        let to = |p: &str| new.find(p).unwrap();
        let at = Place {
            root: id(r"Users\me\Projects"),
            sel: Some(id(r"Users\me\Projects\web\x.js")),
            expanded: vec![id("Users"), id(r"Users\me\Projects\web"), id("x")],
        };
        let got = carry(&old, &new, &l, &at);
        assert_ne!(got.root, at.root, "the ids really differ");
        assert_eq!(
            got,
            Place {
                root: to(r"Users\me\Projects"),
                sel: Some(to(r"users\me\projects\web\x.js")),
                expanded: vec![to("Users"), to(r"Users\me\Projects\web")],
            }
        );
    }

    #[test]
    fn gone_folders_give_the_nearest_ancestor() {
        let old = tree(&OLD);
        let new = tree(&[r"Users\me\Projects\app"]); // now a file
        let l = labels(&new, r"nowhere");
        let at = |root: &str, sel: &str| {
            let p = Place { root: old.find(root).unwrap(), sel: old.find(sel), expanded: Vec::new() };
            let r = carry(&old, &new, &l, &p);
            (new.path(r.root), r.sel)
        };
        assert_eq!(at(r"Users\me\Projects\web", r"Users\me\Projects\web\x.js"), (r"Users\me\Projects".into(), None));
        assert_eq!(at(r"Users\me\Projects\app\target", "z.bin"), (r"Users\me\Projects".into(), None), "not a file");
        assert_eq!(at("x", "x"), (String::new(), None));
        let odd = Place { root: 9_999, sel: Some(9_999), expanded: vec![9_999, 0] };
        assert_eq!(carry(&old, &new, &l, &odd), Place { root: 0, sel: None, expanded: vec![0] });
    }

    #[test]
    fn privacy_folders_stay_closed() {
        let old = tree(&OLD);
        let new = tree(&OLD);
        let l = labels(&new, r"Users\me\Diary");
        let id = |p: &str| old.find(p).unwrap();
        let (diary, year, may) =
            (id(r"Users\me\Diary"), id(r"Users\me\Diary\2026"), id(r"Users\me\Diary\2026\may.txt"));
        let got = carry(&old, &new, &l, &Place { root: year, sel: Some(may), expanded: vec![diary, year] });
        assert_eq!(got, Place { root: new.find(r"Users\me").unwrap(), sel: None, expanded: vec![] });
        let got = carry(&old, &new, &l, &Place { root: 0, sel: Some(diary), expanded: vec![] });
        assert_eq!(got.sel, new.find(r"Users\me\Diary"), "the folder itself is shown");
    }
}
