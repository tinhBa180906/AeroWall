//! Embedded SQLite WAL persistence layer for `aerowall-core`.

pub mod migrations;
pub mod repository;

use std::fmt;
use std::path::Path;

use rusqlite::Connection;

use crate::error::CoreResult;

/// SQLite storage handle enforcing WAL mode, foreign keys, and schema migrations.
pub struct Storage {
    conn: Connection,
}

impl fmt::Debug for Storage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Storage").finish_non_exhaustive()
    }
}

impl Storage {
    /// Opens or creates a file-backed SQLite database at `path` in WAL mode,
    /// enables foreign keys, configures `busy_timeout`, and runs pending migrations.
    ///
    /// # Errors
    /// Returns [`crate::error::CoreError`] if parent directory creation, opening,
    /// PRAGMA configuration, or migration fails.
    pub fn open(path: impl AsRef<Path>) -> CoreResult<Self> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }

        let mut conn = Connection::open(path_ref)?;
        configure_connection(&conn, true)?;
        migrations::run_migrations(&mut conn)?;
        Ok(Self { conn })
    }

    /// Opens an ephemeral in-memory SQLite database for fast unit/integration tests.
    ///
    /// # Errors
    /// Returns [`crate::error::CoreError`] if SQLite initialization or migration fails.
    pub fn open_in_memory() -> CoreResult<Self> {
        let mut conn = Connection::open_in_memory()?;
        configure_connection(&conn, false)?;
        migrations::run_migrations(&mut conn)?;
        Ok(Self { conn })
    }

    /// Re-runs schema migrations (idempotent).
    ///
    /// # Errors
    /// Returns [`crate::error::CoreError`] if migration verification fails.
    pub fn run_migrations(&mut self) -> CoreResult<()> {
        migrations::run_migrations(&mut self.conn)
    }

    /// Returns the active SQLite `PRAGMA journal_mode` value (e.g. `"wal"`).
    ///
    /// # Errors
    /// Returns [`crate::error::CoreError::Database`] if the query fails.
    pub fn pragma_journal_mode(&self) -> CoreResult<String> {
        let mode: String = self
            .conn
            .query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
        Ok(mode)
    }

    /// Returns whether SQLite `PRAGMA foreign_keys` is currently enabled.
    ///
    /// # Errors
    /// Returns [`crate::error::CoreError::Database`] if the query fails.
    pub fn pragma_foreign_keys(&self) -> CoreResult<bool> {
        let enabled: i64 = self
            .conn
            .query_row("PRAGMA foreign_keys;", [], |row| row.get(0))?;
        Ok(enabled != 0)
    }
}

fn configure_connection(conn: &Connection, file_backed: bool) -> CoreResult<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON;")?;
    if file_backed {
        let _: String = conn.query_row("PRAGMA journal_mode = WAL;", [], |row| row.get(0))?;
    }
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}
