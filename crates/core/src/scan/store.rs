//! `scan.db`: the latest scan of each drive, so the app shows it again after a restart without
//! rescanning. Derived data: a wrong `SCAN_VERSION` or a corrupt file means delete and start empty.
//!
//! What changed after the scan is not rewritten into the node rows, they stay as the scan read them: `removed`
//! lists the detached subtree roots (in-memory ids = stored ids), `binned` what of them is in the Recycle Bin;
//! [`Store::load`] applies both (`Tree::remove`, `Tree::add_binned`).

use super::tree::{Node, NodeId, Sums, Tree};
use super::{Source, SCAN_VERSION};
use crate::error::{Error, Result};
use rusqlite::types::Type;
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Store {
    conn: Connection,
}

/// What is stored about a scan besides its nodes.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanMeta {
    pub drive: String,
    pub source: super::Source,
    /// Unix ms when it finished.
    pub finished_at: i64,
    pub took_ms: u64,
    /// Ignored by [`Store::save`] (the tree's own count is stored); filled by [`Store::load`].
    pub nodes: u64,
    /// MFT scans: clusters in use per the volume's $Bitmap, in bytes (`mft::Stats::used_bytes`).
    pub used_bytes: Option<u64>,
    /// The MFT was planned but the walk ran: why (an error code).
    pub fallback: Option<String>,
    /// Walk: folders that could not be listed, and the first few of them (full paths).
    pub denied_count: u64,
    pub denied: Vec<String>,
}

/// A stored scan, listed without loading its tree (`scan_list`).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredScan {
    pub drive_id: String,
    pub source: super::Source,
    pub finished_at: i64,
    pub took_ms: u64,
    /// Nodes still in the tree (recycled ones subtracted).
    pub nodes: u64,
}

// Sizes and FILETIMEs fit i64 (a FILETIME reaches i64::MAX in the year 30828), so `as i64` is lossless.
const SCHEMA: &str = "
CREATE TABLE scans (
    drive       TEXT PRIMARY KEY NOT NULL,
    source      TEXT NOT NULL,
    finished_at INTEGER NOT NULL,
    took_ms     INTEGER NOT NULL,
    volume_used INTEGER,
    nodes       INTEGER NOT NULL,
    used_bytes  INTEGER,
    fallback    TEXT,
    denied_n    INTEGER NOT NULL,
    denied      TEXT NOT NULL
);
CREATE TABLE removed (
    drive TEXT NOT NULL,
    id    INTEGER NOT NULL,
    nodes INTEGER NOT NULL,
    PRIMARY KEY (drive, id)
) WITHOUT ROWID;
CREATE TABLE nodes (
    drive    TEXT NOT NULL,
    id       INTEGER NOT NULL,
    parent   INTEGER NOT NULL,
    name     TEXT NOT NULL,
    is_dir   INTEGER NOT NULL,
    len      INTEGER NOT NULL,
    alloc    INTEGER NOT NULL,
    files    INTEGER NOT NULL,
    dirs     INTEGER NOT NULL,
    modified INTEGER NOT NULL,
    attrs    INTEGER NOT NULL,
    link_dup INTEGER NOT NULL,
    PRIMARY KEY (drive, id)
) WITHOUT ROWID;
";

/// Came after `SCAN_VERSION` 3 first shipped: added to a file that lacks it, so the scans in it stay.
const BINNED: &str = "
CREATE TABLE IF NOT EXISTS binned (
    drive TEXT PRIMARY KEY NOT NULL,
    len   INTEGER NOT NULL,
    alloc INTEGER NOT NULL,
    files INTEGER NOT NULL,
    dirs  INTEGER NOT NULL
) WITHOUT ROWID;
";

/// A scan without its tree.
struct Head {
    meta: ScanMeta,
    volume_used: Option<u64>,
}

/// What a summary says of a stored scan ([`Store::totals`]); `root`: the drive root's sizes and counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Totals {
    pub meta: ScanMeta,
    pub volume_used: Option<u64>,
    pub root: Sums,
}

/// What changed on a drive since its scan ([`Store::record`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    /// Newly removed subtree roots with their node counts.
    pub removed: Vec<(NodeId, u64)>,
    /// The figures as they are now.
    pub volume_used: Option<u64>,
    pub used_bytes: Option<u64>,
    pub binned: Sums,
}

impl Store {
    /// Opens (creating if missing) `scan.db`. A file of another `SCAN_VERSION`, or one that doesn't
    /// open or parse, is deleted (with its `-wal` / `-shm`) and recreated empty.
    pub fn open(path: &Path) -> Result<Store> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
        }
        if let Ok(conn) = try_open(path) {
            return Ok(Store { conn });
        }
        for p in [path.to_path_buf(), suffixed(path, "-wal"), suffixed(path, "-shm")] {
            match std::fs::remove_file(&p) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(Error::io(&p, e)),
                _ => {}
            }
        }
        Ok(Store { conn: try_open(path)? })
    }

    /// Replaces the drive's stored scan with `tree` (one transaction).
    pub fn save(&mut self, meta: &ScanMeta, tree: &Tree) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("DELETE FROM nodes WHERE drive = ?1", [&meta.drive])?;
        tx.execute("DELETE FROM scans WHERE drive = ?1", [&meta.drive])?;
        tx.execute("DELETE FROM removed WHERE drive = ?1", [&meta.drive])?;
        // A tree changed before it was saved: the rows are the scan's, the changes go beside them.
        let changed = tree.as_scanned();
        {
            let mut ins = tx.prepare_cached("INSERT INTO nodes VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)")?;
            for id in tree.ids() {
                let n = changed.get(&id).unwrap_or_else(|| tree.node(id));
                ins.execute(params![
                    meta.drive,
                    id,
                    n.parent,
                    tree.name(id),
                    n.is_dir,
                    n.len as i64,
                    n.alloc as i64,
                    n.files as i64,
                    n.dirs as i64,
                    n.modified as i64,
                    n.attrs,
                    n.link_dup,
                ])?;
            }
        }
        tx.execute(
            "INSERT INTO scans VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)",
            params![
                meta.drive,
                meta.source.as_str(),
                meta.finished_at,
                meta.took_ms as i64,
                tree.volume_used.map(|v| v as i64),
                tree.len() as i64,
                meta.used_bytes.map(|v| v as i64),
                meta.fallback,
                meta.denied_count as i64,
                serde_json::to_string(&meta.denied)?,
            ],
        )?;
        put_binned(&tx, &meta.drive, &tree.binned())?;
        let mut ins = tx.prepare_cached("INSERT INTO removed VALUES (?1,?2,?3)")?;
        for (id, nodes) in tree.removed_roots() {
            ins.execute(params![meta.drive, id, nodes as i64])?;
        }
        drop(ins);
        tx.commit()?;
        Ok(())
    }

    /// Records what changed since the scan of `drive` that finished at `finished_at`. A newer scan of the drive in
    /// the meantime, or one not saved yet: nothing to do (`false`).
    pub fn record(&mut self, drive: &str, finished_at: i64, c: &Changes) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "UPDATE scans SET volume_used = ?3, used_bytes = ?4 WHERE drive = ?1 AND finished_at = ?2",
            params![drive, finished_at, c.volume_used.map(|v| v as i64), c.used_bytes.map(|v| v as i64)],
        )?;
        if n == 0 {
            return Ok(false);
        }
        put_binned(&tx, drive, &c.binned)?;
        {
            let mut ins = tx.prepare_cached("INSERT OR REPLACE INTO removed VALUES (?1,?2,?3)")?;
            for &(id, nodes) in &c.removed {
                ins.execute(params![drive, id, nodes as i64])?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// Every stored scan, without loading trees.
    pub fn list(&self) -> Result<Vec<StoredScan>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.drive, s.source, s.finished_at, s.took_ms,
                    s.nodes - coalesce((SELECT sum(r.nodes) FROM removed r WHERE r.drive = s.drive), 0)
             FROM scans s ORDER BY s.drive",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (drive_id, source, finished_at, took_ms, nodes) = row?;
            let Some(source) = Source::parse(&source) else { continue };
            out.push(StoredScan { drive_id, source, finished_at, took_ms: took_ms as u64, nodes: nodes.max(0) as u64 });
        }
        Ok(out)
    }

    /// The row of `drive`'s scan; `nodes`: as scanned.
    fn head(&self, drive: &str) -> Result<Option<Head>> {
        let row = self.conn.query_row(
            "SELECT source, finished_at, took_ms, volume_used, nodes, used_bytes, fallback, denied_n, denied
             FROM scans WHERE drive = ?1",
            [drive],
            |r| {
                Ok((
                    (r.get::<_, String>(0)?, r.get(1)?, r.get::<_, i64>(2)?),
                    (r.get::<_, Option<i64>>(3)?, r.get::<_, i64>(4)?, r.get::<_, Option<i64>>(5)?),
                    (r.get::<_, Option<String>>(6)?, r.get::<_, i64>(7)?, r.get::<_, String>(8)?),
                ))
            },
        );
        let ((source, finished_at, took_ms), (volume_used, count, used_bytes), (fallback, denied_n, denied)) = match row
        {
            Ok(r) => r,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let Some(source) = Source::parse(&source) else { return Ok(None) };
        let Ok(denied) = serde_json::from_str::<Vec<String>>(&denied) else { return Ok(None) };
        let meta = ScanMeta {
            drive: drive.to_string(),
            source,
            finished_at,
            took_ms: took_ms as u64,
            nodes: u64::try_from(count).unwrap_or(0),
            used_bytes: used_bytes.map(|v| v as u64),
            fallback,
            denied_count: denied_n as u64,
            denied,
        };
        Ok(Some(Head { meta, volume_used: volume_used.map(|v| v as u64) }))
    }

    /// The figures of `drive`'s stored scan as [`Store::load`] would have them, from a few rows: the drive root's,
    /// less the removed subtrees' (`meta.nodes` too), and what of them is in the Recycle Bin.
    pub fn totals(&self, drive: &str) -> Result<Option<Totals>> {
        let Some(Head { mut meta, volume_used }) = self.head(drive)? else { return Ok(None) };
        let mut node = self
            .conn
            .prepare_cached("SELECT parent, is_dir, len, alloc, files, dirs FROM nodes WHERE drive = ?1 AND id = ?2")?;
        let mut row = |id: NodeId| -> Result<Option<(NodeId, Sums)>> {
            let r = node.query_row(params![drive, id], |r| {
                let n = |i| r.get::<_, i64>(i).map(|v| v as u64);
                let (dir, dirs) = (r.get::<_, bool>(1)?, n(5)?);
                Ok((r.get(0)?, Sums { len: n(2)?, alloc: n(3)?, files: n(4)?, dirs: dirs + u64::from(dir) }))
            });
            match r {
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                r => Ok(Some(r?)),
            }
        };
        let Some((_, mut root)) = row(0)? else { return Ok(None) };
        root.dirs -= 1; // itself
        let mut stmt = self.conn.prepare_cached("SELECT id, nodes FROM removed WHERE drive = ?1")?;
        let removed: HashMap<NodeId, i64> =
            stmt.query_map([drive], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<rusqlite::Result<_>>()?;
        // folders above removed ones: whether they went, themselves or with one above them
        let mut gone: HashMap<NodeId, bool> = HashMap::from([(0, false)]);
        for (&id, &nodes) in &removed {
            meta.nodes = meta.nodes.saturating_sub(nodes as u64);
            let Some((parent, sums)) = row(id)? else { return Ok(None) };
            let (mut at, mut seen) = (parent, Vec::new());
            let above = loop {
                if let Some(&g) = gone.get(&at) {
                    break g;
                }
                if seen.len() as u64 > meta.nodes {
                    return Ok(None); // parents in a circle
                }
                seen.push(at);
                if removed.contains_key(&at) {
                    break true;
                }
                let Some((up, _)) = row(at)? else { return Ok(None) };
                at = up;
            };
            gone.extend(seen.into_iter().map(|f| (f, above)));
            if !above {
                root.take(&sums); // else its bytes went with the folder above
            }
        }
        root.add(&self.binned(drive)?);
        Ok(Some(Totals { meta, volume_used, root }))
    }

    /// The stored scan of `drive`, `None` if there is none or its rows don't add up to a tree.
    pub fn load(&self, drive: &str) -> Result<Option<(ScanMeta, Tree)>> {
        let Some(Head { mut meta, volume_used }) = self.head(drive)? else { return Ok(None) };
        let count = usize::try_from(meta.nodes).unwrap_or(0);

        let mut nodes: Vec<Node> = Vec::with_capacity(count);
        let mut names = String::new();
        let mut spans: Vec<(u32, u32)> = Vec::with_capacity(count);
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, parent, name, is_dir, len, alloc, files, dirs, modified, attrs, link_dup
             FROM nodes WHERE drive = ?1 ORDER BY id",
        )?;
        let mut rows = stmt.query([drive])?;
        while let Some(r) = rows.next()? {
            if r.get::<_, i64>(0)? != nodes.len() as i64 {
                return Ok(None); // ids must be 0..n, in order
            }
            let name = r
                .get_ref(2)?
                .as_str()
                .map_err(|e| rusqlite::Error::FromSqlConversionFailure(2, Type::Text, Box::new(e)))?;
            spans.push((names.len() as u32, name.len() as u32));
            names.push_str(name);
            nodes.push(Node {
                parent: r.get(1)?,
                is_dir: r.get(3)?,
                len: r.get::<_, i64>(4)? as u64,
                alloc: r.get::<_, i64>(5)? as u64,
                files: r.get::<_, i64>(6)? as u64,
                dirs: r.get::<_, i64>(7)? as u64,
                modified: r.get::<_, i64>(8)? as u64,
                attrs: r.get(9)?,
                link_dup: r.get(10)?,
            });
        }
        if nodes.len() != count {
            return Ok(None);
        }
        let Some(mut tree) = Tree::from_parts(meta.source, volume_used, nodes, names, spans) else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare_cached("SELECT id FROM removed WHERE drive = ?1 ORDER BY id")?;
        let removed = stmt.query_map([drive], |r| r.get::<_, u32>(0))?.collect::<rusqlite::Result<Vec<u32>>>()?;
        for id in removed {
            tree.remove(id); // an id below one removed earlier is gone already: nothing to do
        }
        tree.add_binned(&self.binned(drive)?);
        meta.nodes = tree.live_len() as u64;
        Ok(Some((meta, tree)))
    }

    fn binned(&self, drive: &str) -> Result<Sums> {
        let row = self.conn.query_row("SELECT len, alloc, files, dirs FROM binned WHERE drive = ?1", [drive], |r| {
            let n = |i| r.get::<_, i64>(i).map(|v| v as u64);
            Ok(Sums { len: n(0)?, alloc: n(1)?, files: n(2)?, dirs: n(3)? })
        });
        match row {
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(Sums::default()),
            r => Ok(r?),
        }
    }
}

fn put_binned(conn: &Connection, drive: &str, s: &Sums) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO binned VALUES (?1,?2,?3,?4,?5)",
        params![drive, s.len as i64, s.alloc as i64, s.files as i64, s.dirs as i64],
    )?;
    Ok(())
}

fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(suffix);
    PathBuf::from(s)
}

/// Opens the file and makes sure it holds exactly this version's schema; any surprise is an error
/// (the caller then deletes the file). The connection is dropped (closed) on the error path.
fn try_open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "cache_size", -65536)?; // 64 MiB: a big save touches many pages
    conn.busy_timeout(Duration::from_secs(5))?;
    let version: u32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    let tables: i64 = conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get(0))?;
    match (version, tables) {
        (0, 0) => {
            let tx = conn.unchecked_transaction()?;
            tx.execute_batch(SCHEMA)?;
            tx.execute_batch(BINNED)?;
            tx.execute_batch(&format!("PRAGMA user_version = {SCAN_VERSION}"))?;
            tx.commit()?;
        }
        (v, _) if v == SCAN_VERSION => {
            // Cheap structural check: the tables must be there and readable.
            conn.query_row("SELECT count(*) FROM scans", [], |r| r.get::<_, i64>(0))?;
            conn.query_row("SELECT count(*) FROM nodes WHERE 0", [], |r| r.get::<_, i64>(0))?;
            conn.query_row("SELECT count(*) FROM removed WHERE 0", [], |r| r.get::<_, i64>(0))?;
            conn.execute_batch(BINNED)?;
        }
        _ => return Err(Error::Refused(format!("scan.db version {version}, want {SCAN_VERSION}"))),
    }
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::{attr, Entry};
    use crate::testutil::TempDir;
    use std::time::Instant;

    fn dir(id: u64, parent: u64, name: &str) -> Entry {
        Entry {
            id,
            parent,
            name: name.into(),
            is_dir: true,
            len: 0,
            alloc: 4096,
            modified: 1,
            attrs: attr::DIRECTORY,
            file_key: None,
        }
    }

    fn file(id: u64, parent: u64, name: &str, len: u64, key: Option<u64>) -> Entry {
        Entry {
            id,
            parent,
            name: name.into(),
            is_dir: false,
            len,
            alloc: (len + 4095) & !4095,
            modified: 133_000_000_000_000_000,
            attrs: attr::HIDDEN,
            file_key: key,
        }
    }

    fn sample(extra: &str) -> Tree {
        let entries = vec![
            dir(0, 0, ""),
            dir(1, 0, "Users"),
            dir(2, 1, "me ünï 名"),
            file(3, 2, "a.bin", 10_000, Some(3)),
            file((1 << 48) + 3, 1, "a-link.bin", 10_000, Some(3)),
            file(4, 2, extra, 5, None),
            file(5, 77, "lost", 1, None),
        ];
        Tree::build(Source::Mft, 0, entries, Some(1_000_000))
    }

    fn meta(drive: &str) -> ScanMeta {
        ScanMeta {
            drive: drive.into(),
            source: Source::Mft,
            finished_at: 1_700_000_000_000,
            took_ms: 1234,
            nodes: 0,
            used_bytes: Some(1 << 40),
            fallback: Some("uacDenied".into()),
            denied_count: 3,
            denied: vec![r"C:\System Volume Information".into(), "C:\\名".into()],
        }
    }

    fn assert_same(a: &Tree, b: &Tree) {
        assert_eq!((a.source, a.volume_used, a.len()), (b.source, b.volume_used, b.len()));
        for id in a.ids() {
            assert_eq!(a.node(id), b.node(id));
            assert_eq!(a.name(id), b.name(id));
            assert_eq!(a.children(id), b.children(id));
        }
    }

    #[test]
    fn round_trip() {
        let t = TempDir::new("store");
        let path = t.path().join("sub").join("scan.db");
        let tree = sample("b.txt");
        {
            let mut s = Store::open(&path).unwrap();
            assert!(s.load("C:").unwrap().is_none());
            s.save(&meta("C:"), &tree).unwrap();
        }
        let s = Store::open(&path).unwrap(); // reopen: survives a restart
        let (m, back) = s.load("C:").unwrap().unwrap();
        assert_eq!(m, ScanMeta { nodes: tree.len() as u64, ..meta("C:") });
        assert_same(&tree, &back);
        assert_eq!(back.gap_bytes(), tree.gap_bytes());
        assert!(back.find("users/ME ünï 名/a.bin").is_some());
    }

    #[test]
    fn no_volume_used_round_trips() {
        let t = TempDir::new("store-nv");
        let tree = Tree::build(Source::Walk, 0, vec![dir(0, 0, "")], None);
        let mut s = Store::open(&t.path().join("scan.db")).unwrap();
        let m = ScanMeta { source: Source::Walk, used_bytes: None, ..meta("D:") };
        s.save(&m, &tree).unwrap();
        let (m2, back) = s.load("D:").unwrap().unwrap();
        assert_eq!((m2.source, back.volume_used, back.len()), (Source::Walk, None, 1));
    }

    #[test]
    fn volume_figures_follow() {
        let t = TempDir::new("store-freed");
        let tree = Tree::build(Source::Mft, 0, vec![dir(0, 0, "")], Some(10_000));
        let mut s = Store::open(&t.path().join("scan.db")).unwrap();
        let m = ScanMeta { used_bytes: Some(9_000), ..meta("C:") };
        s.save(&m, &tree).unwrap();
        let now = Changes { volume_used: Some(6_000), used_bytes: Some(5_000), ..Changes::default() };
        assert!(s.record("C:", m.finished_at, &now).unwrap());
        let (m2, back) = s.load("C:").unwrap().unwrap();
        assert_eq!((back.volume_used, m2.used_bytes), (Some(6_000), Some(5_000)));
    }

    #[test]
    fn version_mismatch_recreates() {
        let t = TempDir::new("store-ver");
        let path = t.path().join("scan.db");
        {
            let mut s = Store::open(&path).unwrap();
            s.save(&meta("C:"), &sample("b.txt")).unwrap();
            s.conn.execute_batch(&format!("PRAGMA user_version = {}", SCAN_VERSION + 1)).unwrap();
        }
        let s = Store::open(&path).unwrap();
        assert!(s.load("C:").unwrap().is_none());
        let v: u32 = s.conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, SCAN_VERSION);
    }

    #[test]
    fn garbage_file_recreates() {
        let t = TempDir::new("store-bad");
        let path = t.path().join("scan.db");
        std::fs::write(&path, vec![0x5au8; 20_000]).unwrap();
        std::fs::write(suffixed(&path, "-wal"), b"junk").unwrap();
        let mut s = Store::open(&path).unwrap();
        assert!(s.load("C:").unwrap().is_none());
        s.save(&meta("C:"), &sample("b.txt")).unwrap();
        assert!(s.load("C:").unwrap().is_some());
    }

    #[test]
    fn foreign_sqlite_file_recreates() {
        let t = TempDir::new("store-foreign");
        let path = t.path().join("scan.db");
        Connection::open(&path).unwrap().execute_batch("CREATE TABLE x(a); INSERT INTO x VALUES (1);").unwrap();
        let s = Store::open(&path).unwrap(); // user_version 0 but not empty
        assert!(s.load("C:").unwrap().is_none());
    }

    #[test]
    fn drives_are_independent_and_resave_replaces() {
        let t = TempDir::new("store-two");
        let mut s = Store::open(&t.path().join("scan.db")).unwrap();
        let c1 = sample("one.txt");
        let d = sample("d-only.txt");
        s.save(&meta("C:"), &c1).unwrap();
        s.save(&meta("D:"), &d).unwrap();
        assert!(s.load("E:").unwrap().is_none());
        assert_same(&s.load("C:").unwrap().unwrap().1, &c1);
        assert_same(&s.load("D:").unwrap().unwrap().1, &d);

        // re-save C: with a smaller tree: old rows are gone, D: untouched
        let small = Tree::build(Source::Mft, 0, vec![dir(0, 0, ""), file(1, 0, "only.txt", 3, None)], None);
        s.save(&ScanMeta { finished_at: 5, ..meta("C:") }, &small).unwrap();
        let (m, back) = s.load("C:").unwrap().unwrap();
        assert_eq!((m.finished_at, m.nodes), (5, 2));
        assert_same(&back, &small);
        assert!(back.find("Users").is_none());
        assert_same(&s.load("D:").unwrap().unwrap().1, &d);
        let rows: i64 = s.conn.query_row("SELECT count(*) FROM nodes", [], |r| r.get(0)).unwrap();
        assert_eq!(rows as usize, 2 + d.len());
    }

    #[test]
    fn removals_survive_a_reload_and_a_new_scan_clears_them() {
        let t = TempDir::new("store-rm");
        let path = t.path().join("scan.db");
        let mut tree = sample("b.txt");
        let m = meta("C:");
        let mut s = Store::open(&path).unwrap();
        s.save(&m, &tree).unwrap();
        let me = tree.find(r"Users\me ünï 名").unwrap();
        let r = tree.remove(me).unwrap();
        let now = Changes { removed: vec![(me, r.nodes)], ..Changes::default() };
        assert!(s.record("C:", m.finished_at, &now).unwrap());
        assert!(!s.record("C:", m.finished_at + 1, &now).unwrap(), "another scan");
        assert!(!s.record("D:", m.finished_at, &now).unwrap(), "no such drive");

        let (m2, back) = Store::open(&path).unwrap().load("C:").unwrap().unwrap();
        assert_eq!(m2.nodes, tree.live_len() as u64);
        assert!(!back.is_live(me) && back.find(r"Users\me ünï 名").is_none());
        assert_eq!(back.root_alloc(), tree.root_alloc());
        assert_eq!(back.children(0), tree.children(0));
        let list = s.list().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!((list[0].drive_id.as_str(), list[0].nodes), ("C:", tree.live_len() as u64));
        assert_eq!((list[0].source, list[0].finished_at, list[0].took_ms), (Source::Mft, m.finished_at, 1234));

        // a fresh scan replaces the removals with its own (none)
        s.save(&ScanMeta { finished_at: 9, ..meta("C:") }, &sample("b.txt")).unwrap();
        let (_, fresh) = s.load("C:").unwrap().unwrap();
        assert!(fresh.find(r"Users\me ünï 名").is_some());
        // saving a tree that already has removals keeps them
        s.save(&m, &tree).unwrap();
        let (_, again) = s.load("C:").unwrap().unwrap();
        assert!(again.find(r"Users\me ünï 名").is_none());
        assert_eq!(again.live_len(), tree.live_len());
        assert_eq!(again.node(0), tree.node(0), "taken off once, not twice");
    }

    #[test]
    fn totals_are_the_loaded_trees() {
        let t = TempDir::new("store-totals");
        let mut s = Store::open(&t.path().join("scan.db")).unwrap();
        assert!(s.totals("C:").unwrap().is_none());
        let mut entries =
            vec![dir(0, 0, ""), dir(1, 0, "$Recycle.Bin"), dir(2, 0, "a"), dir(3, 2, "b"), dir(4, 3, "c")];
        entries.extend((5..25).map(|i| file(i, 1 + i % 4, &format!("f{i}"), i * 1000, None)));
        let mut tree = Tree::build(Source::Mft, 0, entries, Some(900_000));
        let m = meta("C:");
        s.save(&m, &tree).unwrap();
        let same = |s: &Store, step: &str| {
            let (meta, back) = s.load("C:").unwrap().unwrap();
            let t = s.totals("C:").unwrap().unwrap();
            let r = back.node(0);
            assert_eq!(t.root, Sums { len: r.len, alloc: r.alloc, files: r.files, dirs: r.dirs }, "{step}");
            assert_eq!((t.meta, t.volume_used), (meta, back.volume_used), "{step}");
        };
        same(&s, "as scanned");
        // a file, then a folder above it, then one above that; and one of its own, recycled
        for (path, binned) in [(r"a\b\c\f7", false), (r"a\b\c", true), ("a", false), (r"$Recycle.Bin\f8", false)] {
            let id = tree.find(path).unwrap();
            let r = tree.remove(id).unwrap();
            if binned {
                tree.add_binned(&(&r).into());
            }
            let now = Changes {
                removed: vec![(id, r.nodes)],
                volume_used: Some(800_000),
                used_bytes: Some(700_000),
                binned: tree.binned(),
            };
            assert!(s.record("C:", m.finished_at, &now).unwrap());
            same(&s, path);
        }
        s.save(&m, &tree).unwrap();
        same(&s, "saved whole");
    }

    #[test]
    fn what_went_to_the_bin_survives_a_reload() {
        let t = TempDir::new("store-bin");
        let path = t.path().join("scan.db");
        let mut entries = vec![dir(0, 0, ""), dir(1, 0, "$RECYCLE.BIN"), dir(2, 0, "x")];
        entries.extend([file(3, 1, "$R1", 5_000, None), file(4, 2, "a", 90_000, None), file(5, 2, "b", 70_000, None)]);
        let mut tree = Tree::build(Source::Mft, 0, entries, Some(1_000_000));
        let scanned = tree.clone();
        let m = meta("C:");
        let mut s = Store::open(&path).unwrap();
        // a scan.db from before this table keeps its scans
        s.save(&m, &tree).unwrap();
        s.conn.execute_batch("DROP TABLE binned").unwrap();
        let mut s = Store::open(&path).unwrap();
        assert_same(&s.load("C:").unwrap().unwrap().1, &tree);

        let a = tree.find(r"x\a").unwrap();
        let r = tree.remove(a).unwrap();
        tree.add_binned(&(&r).into());
        assert_eq!(tree.node(0), scanned.node(0), "still on the drive");
        let now =
            Changes { removed: vec![(a, r.nodes)], binned: tree.binned(), volume_used: Some(1), used_bytes: None };
        assert!(s.record("C:", m.finished_at, &now).unwrap());
        let by_record = s.load("C:").unwrap().unwrap().1;
        s.save(&m, &tree).unwrap();
        let by_save = s.load("C:").unwrap().unwrap().1;
        for back in [by_record, by_save] {
            assert_eq!(back.binned(), tree.binned());
            for id in tree.ids().filter(|&i| tree.is_live(i)) {
                assert_eq!(back.node(id), tree.node(id));
                assert_eq!(back.children(id), tree.children(id));
            }
        }
        // the next scan sees the bin as it is
        s.save(&ScanMeta { finished_at: 9, ..m }, &scanned).unwrap();
        assert_eq!(s.load("C:").unwrap().unwrap().1.binned(), Sums::default());
    }

    #[test]
    fn corrupt_rows_load_as_none() {
        let t = TempDir::new("store-rows");
        let mut s = Store::open(&t.path().join("scan.db")).unwrap();
        s.save(&meta("C:"), &sample("b.txt")).unwrap();
        s.conn.execute("UPDATE nodes SET parent = 9999 WHERE id = 3", []).unwrap();
        assert!(s.load("C:").unwrap().is_none());
    }

    #[test]
    #[ignore = "perf: 1.5M nodes (run with --release)"]
    fn a_million_and_a_half_nodes_save_load() {
        // folders of 8 below each other, names as long as real ones: 1.5M files take ~25 characters each
        let n = 1_500_000u64;
        let mut e = vec![dir(0, 0, "")];
        let dirs = n / 8;
        for i in 1..=dirs {
            e.push(dir(i, i / 8, &format!("some-package-{i:06}")));
        }
        for i in 0..n - dirs {
            let name = format!(
                "module.{:08x}.chunk.{}",
                i * 2_654_435_761 % 0xffff_ffff,
                ["js", "map", "dll", "h"][i as usize % 4]
            );
            e.push(file(dirs + 1 + i, 1 + (i * 7919) % dirs, &name, i * 7919 % 500_000, None));
        }
        let tree = Tree::build(Source::Mft, 0, e, None);
        let t = TempDir::new("store-perf");
        let mut s = Store::open(&t.path().join("scan.db")).unwrap();
        let start = Instant::now();
        s.save(&meta("C:"), &tree).unwrap();
        eprintln!("save {} nodes: {:?}", tree.len(), start.elapsed());
        drop(s);
        let s = Store::open(&t.path().join("scan.db")).unwrap();
        for _ in 0..3 {
            let start = Instant::now();
            let (_, back) = s.load("C:").unwrap().unwrap();
            eprintln!("load: {:?}", start.elapsed());
            let start = Instant::now();
            let labels = crate::scan::labels::Labels::compute(&back, &crate::protect::Protect::base());
            eprintln!("labels: {:?}", start.elapsed());
            assert!(!labels.private(0));
            assert_eq!(back.len(), tree.len());
            assert_eq!(back.node(0), tree.node(0));
        }
        let start = Instant::now();
        assert_eq!(s.list().unwrap().len(), 1);
        eprintln!("list: {:?}", start.elapsed());
        let start = Instant::now();
        assert_eq!(s.totals("C:").unwrap().unwrap().root.alloc, tree.root_alloc());
        eprintln!("totals: {:?}", start.elapsed());
    }
}
