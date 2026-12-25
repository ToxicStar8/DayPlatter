use rusqlite::{Connection, OptionalExtension, Result, params};
use std::path::Path;

pub enum Condition {
    Create,
    Replace(String),
}

pub fn open(data: &Path) -> Result<Connection> {
    // Never bootstrap an owner from a network request or a missing identity file.
    let db = Connection::open_with_flags(
        data.join("identity.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_URI,
    )?;
    db.query_row(
        "SELECT name, password_hash FROM owner WHERE id = 1",
        [],
        |_| Ok(()),
    )?;
    let snapshot = data.join("snapshot.sqlite3");
    if !snapshot.exists() {
        drop(Connection::open(&snapshot)?);
    }
    db.execute(
        "ATTACH DATABASE ?1 AS ledger",
        [snapshot.to_string_lossy().as_ref()],
    )?;
    db.execute_batch(
        "PRAGMA synchronous = FULL;
         PRAGMA ledger.synchronous = FULL;
         CREATE TABLE IF NOT EXISTS ledger.snapshot (
             id INTEGER PRIMARY KEY CHECK (id = 1),
             version TEXT NOT NULL,
             payload BLOB NOT NULL
         ) STRICT;",
    )?;
    Ok(db)
}

pub fn read(db: &Connection) -> Result<Option<(String, Vec<u8>)>> {
    db.query_row(
        "SELECT version, payload FROM ledger.snapshot WHERE id = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

// The condition and the write belong to a single SQLite statement, even across processes.
pub fn write(db: &Connection, condition: Condition, payload: &[u8]) -> Result<Option<String>> {
    match condition {
        Condition::Create => db.query_row(
            "INSERT INTO ledger.snapshot VALUES (1, lower(hex(randomblob(16))), ?1)
             ON CONFLICT(id) DO NOTHING RETURNING version",
            [payload],
            |row| row.get(0),
        ),
        Condition::Replace(previous) => db.query_row(
            "UPDATE ledger.snapshot SET version = lower(hex(randomblob(16))), payload = ?1
             WHERE id = 1 AND version = ?2 RETURNING version",
            params![payload, previous],
            |row| row.get(0),
        ),
    }
    .optional()
}
