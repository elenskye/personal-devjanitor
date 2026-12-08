//! `scan.db`: the latest scan of each drive, so the app shows it again after a restart without
//! rescanning. Derived data: a wrong `SCAN_VERSION` or a corrupt file means delete and start empty.

use super::tree::{Node, Tree};
use super::{Source, SCAN_VERSION};
use crate::error::{Error, Result};
use rusqlite::types::Type;
use rusqlite::{params, Connection};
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
    used_bytes  INTEGER
);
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
        {
            let mut ins = tx.prepare_cached("INSERT INTO nodes VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)")?;
            for id in tree.ids() {
                let n = tree.node(id);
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
            "INSERT INTO scans VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![
                meta.drive,
                meta.source.as_str(),
                meta.finished_at,
                meta.took_ms as i64,
                tree.volume_used.map(|v| v as i64),
                tree.len() as i64,
                meta.used_bytes.map(|v| v as i64)
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The stored scan of `drive`, `None` if there is none or its rows don't add up to a tree.
    pub fn load(&self, drive: &str) -> Result<Option<(ScanMeta, Tree)>> {
        let row = self.conn.query_row(
            "SELECT source, finished_at, took_ms, volume_used, nodes, used_bytes FROM scans WHERE drive = ?1",
            [drive],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, Option<i64>>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                ))
            },
        );
        let (source, finished_at, took_ms, volume_used, count, used_bytes) = match row {
            Ok(r) => r,
            Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        let source = match source.as_str() {
            "mft" => Source::Mft,
            "walk" => Source::Walk,
            _ => return Ok(None),
        };
        let count = usize::try_from(count).unwrap_or(0);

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
        let Some(tree) = Tree::from_parts(source, volume_used.map(|v| v as u64), nodes, names, spans) else {
            return Ok(None);
        };
        let meta = ScanMeta {
            drive: drive.to_string(),
            source,
            finished_at,
            took_ms: took_ms as u64,
            nodes: count as u64,
            used_bytes: used_bytes.map(|v| v as u64),
        };
        Ok(Some((meta, tree)))
    }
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
            tx.execute_batch(&format!("PRAGMA user_version = {SCAN_VERSION}"))?;
            tx.commit()?;
        }
        (v, _) if v == SCAN_VERSION => {
            // Cheap structural check: the tables must be there and readable.
            conn.query_row("SELECT count(*) FROM scans", [], |r| r.get::<_, i64>(0))?;
            conn.query_row("SELECT count(*) FROM nodes WHERE 0", [], |r| r.get::<_, i64>(0))?;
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
    fn corrupt_rows_load_as_none() {
        let t = TempDir::new("store-rows");
        let mut s = Store::open(&t.path().join("scan.db")).unwrap();
        s.save(&meta("C:"), &sample("b.txt")).unwrap();
        s.conn.execute("UPDATE nodes SET parent = 9999 WHERE id = 3", []).unwrap();
        assert!(s.load("C:").unwrap().is_none());
    }

    #[test]
    #[ignore = "perf: 1M nodes (run with --release)"]
    fn million_nodes_save_load() {
        let n = 1_000_000u64;
        let mut e = vec![dir(0, 0, "")];
        let dirs = n / 20;
        for i in 1..=dirs {
            e.push(dir(i, i / 8, &format!("dir{i}")));
        }
        for i in 0..n - dirs {
            e.push(file(dirs + 1 + i, 1 + (i * 7919) % dirs, &format!("file{i}.dat"), i % 50_000, None));
        }
        let tree = Tree::build(Source::Mft, 0, e, None);
        let t = TempDir::new("store-perf");
        let mut s = Store::open(&t.path().join("scan.db")).unwrap();
        let start = Instant::now();
        s.save(&meta("C:"), &tree).unwrap();
        eprintln!("save {} nodes: {:?}", tree.len(), start.elapsed());
        let start = Instant::now();
        let (_, back) = s.load("C:").unwrap().unwrap();
        eprintln!("load: {:?}", start.elapsed());
        assert_eq!(back.len(), tree.len());
        assert_eq!(back.root_alloc(), tree.root_alloc());
    }
}
