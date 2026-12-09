//! `app.db`: settings; the Agent's conversation (turns and cards), its rules and the edited SKILL.
//!
//! Schema changes are an ordered list of migrations, applied by `PRAGMA user_version`
//! (= how many migrations this database has). Each runs in its own transaction together with the
//! version bump, so a crash leaves the database at a whole version.

use crate::error::{Error, Result};
use rusqlite::Connection;
use std::path::Path;
use std::time::Duration;

pub struct Migration {
    /// 1-based; equals the `user_version` after this migration ran. Must be its index + 1 (tested).
    pub version: u32,
    pub sql: &'static str,
}

/// RULE: once a migration has shipped in a release it is NEVER edited, reordered or removed; schema
/// changes only APPEND a new migration (`version` = previous + 1). `tests::shipped_migrations_are_frozen`
/// pins the text of every shipped one; add the new migration's checksum there when it ships.
pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        sql: "CREATE TABLE settings (
            key   TEXT PRIMARY KEY NOT NULL,
            value TEXT NOT NULL            -- JSON
          ) STRICT;",
    },
    // v2 AGENT (`agent::store`): the conversation as JSON rows in order (rowid), the rules the owner added
    // from rule cards, the edited SKILL (key `skill`; no row = the default).
    Migration {
        version: 2,
        sql: "CREATE TABLE agent_turns (
            id   TEXT PRIMARY KEY NOT NULL,
            body TEXT NOT NULL             -- AgentTurn JSON
          ) STRICT;
          CREATE TABLE agent_cards (
            id   TEXT PRIMARY KEY NOT NULL,
            body TEXT NOT NULL             -- AgentCard JSON
          ) STRICT;
          CREATE TABLE agent_rules (
            id         TEXT PRIMARY KEY NOT NULL,
            name       TEXT NOT NULL,
            pattern    TEXT NOT NULL,      -- below the user folder, `*` = one folder
            rebuild    TEXT NOT NULL,
            default_on INTEGER NOT NULL,
            added_at   INTEGER NOT NULL    -- Unix ms
          ) STRICT;
          CREATE TABLE agent_kv (
            key   TEXT PRIMARY KEY NOT NULL,
            value TEXT NOT NULL
          ) STRICT;",
    },
];

/// Opens (creating if missing) `app.db` at `path` and brings its schema up to date.
pub fn open(path: &Path) -> Result<Connection> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    }
    let conn = Connection::open(path)?;
    // WAL: readers don't block the writer (scan / Agent threads later). Returns the mode it ended up in.
    let _: String = conn.query_row("PRAGMA journal_mode = WAL", [], |r| r.get(0))?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

/// In-memory database with the full schema (tests).
pub fn open_in_memory() -> Result<Connection> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> Result<()> {
    conn.pragma_update(None, "foreign_keys", true)?;
    conn.pragma_update(None, "synchronous", "NORMAL")?; // safe with WAL, far fewer fsyncs
    conn.busy_timeout(Duration::from_secs(5))?;
    Ok(())
}

pub fn user_version(conn: &Connection) -> Result<u32> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Applies the migrations the database doesn't have yet; returns the resulting version.
pub fn migrate(conn: &Connection) -> Result<u32> {
    migrate_with(conn, MIGRATIONS)
}

fn migrate_with(conn: &Connection, migrations: &[Migration]) -> Result<u32> {
    let known = migrations.len() as u32;
    let mut current = user_version(conn)?;
    if current > known {
        return Err(Error::DbTooNew { found: current, known });
    }
    for m in &migrations[current as usize..] {
        debug_assert_eq!(m.version, current + 1, "migrations out of order");
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(m.sql)?;
        // PRAGMA can't take a bound parameter; the value is our own integer.
        tx.execute_batch(&format!("PRAGMA user_version = {}", m.version))?;
        tx.commit()?;
        current = m.version;
    }
    Ok(current)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    /// FNV-1a 64 of a migration's SQL, CRs dropped (a Windows checkout may turn LF into CRLF).
    fn checksum(s: &str) -> u64 {
        s.bytes()
            .filter(|&b| b != b'\r')
            .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
    }

    #[test]
    fn versions_are_contiguous_from_one() {
        for (i, m) in MIGRATIONS.iter().enumerate() {
            assert_eq!(m.version as usize, i + 1, "migration #{i} must have version {}", i + 1);
        }
    }

    /// Shipped migrations must not change. If this fails you edited a shipped migration: revert it and
    /// append a new one instead. When a new migration ships, add its checksum here (print it with
    /// `cargo test -p devjanitor-core shipped -- --nocapture`).
    #[test]
    fn shipped_migrations_are_frozen() {
        const SHIPPED: &[u64] = &[
            // v1 settings: not shipped yet (pre-1.0.0); pinned now so the first release freezes it.
            0xde3e_2022_251d_d8a4,
            // v2 agent: not shipped yet either.
            0x617e_7f9b_dc52_94f3,
        ];
        for m in MIGRATIONS {
            println!("v{}: {:#018x}", m.version, checksum(m.sql));
        }
        assert!(SHIPPED.len() <= MIGRATIONS.len(), "a shipped migration was removed");
        for (i, want) in SHIPPED.iter().enumerate() {
            assert_eq!(checksum(MIGRATIONS[i].sql), *want, "shipped migration v{} was edited", i + 1);
        }
    }

    #[test]
    fn fresh_db_gets_everything() {
        let conn = open_in_memory().unwrap();
        assert_eq!(user_version(&conn).unwrap(), MIGRATIONS.len() as u32);
        let n: i64 =
            conn.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'settings'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        let fk: i64 = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
        assert_eq!(fk, 1);
    }

    #[test]
    fn file_db_is_wal_and_reopens() {
        let t = TempDir::new("db");
        let path = t.path().join("nested").join("app.db");
        {
            let conn = open(&path).unwrap();
            let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
            assert_eq!(mode, "wal");
            conn.execute("INSERT INTO settings(key, value) VALUES ('k', '1')", []).unwrap();
        }
        let conn = open(&path).unwrap(); // second open: no migration re-runs (CREATE TABLE would fail)
        assert_eq!(user_version(&conn).unwrap(), MIGRATIONS.len() as u32);
        let v: String = conn.query_row("SELECT value FROM settings WHERE key='k'", [], |r| r.get(0)).unwrap();
        assert_eq!(v, "1");
    }

    #[test]
    fn later_migrations_apply_incrementally() {
        let conn = Connection::open_in_memory().unwrap();
        let v1 = [Migration { version: 1, sql: "CREATE TABLE a (x INTEGER) STRICT;" }];
        assert_eq!(migrate_with(&conn, &v1).unwrap(), 1);
        let v2 = [
            Migration { version: 1, sql: "CREATE TABLE a (x INTEGER) STRICT;" },
            Migration { version: 2, sql: "CREATE TABLE b (y INTEGER REFERENCES a(x)) STRICT;" },
        ];
        assert_eq!(migrate_with(&conn, &v2).unwrap(), 2);
        assert_eq!(migrate_with(&conn, &v2).unwrap(), 2); // no-op
    }

    #[test]
    fn failed_migration_rolls_back_whole() {
        let conn = Connection::open_in_memory().unwrap();
        let bad = [
            Migration { version: 1, sql: "CREATE TABLE a (x INTEGER) STRICT;" },
            Migration { version: 2, sql: "CREATE TABLE b (y INTEGER); SELECT nope FROM nowhere;" },
        ];
        assert!(migrate_with(&conn, &bad).is_err());
        assert_eq!(user_version(&conn).unwrap(), 1);
        let n: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'b'", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "half-applied migration left behind");
    }

    #[test]
    fn newer_db_is_refused() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version = 99").unwrap();
        assert!(matches!(migrate(&conn), Err(Error::DbTooNew { found: 99, .. })));
    }
}
