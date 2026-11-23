//! SQLite store: migrations, presence history, alerts. Owned by the helper.

mod devices;
mod migrations;
mod presence;

use lanhawk_core::DeviceId;
use rusqlite::Connection;
use std::path::Path;

pub use alerts::UNSHOWN_ALERTS_MAX;
pub use presence::Interval;

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("device {0:?} not found")]
    NotFound(DeviceId),
    #[error("invalid: {0}")]
    Invalid(&'static str),
}

/// The Lanhawk database. Single writer: only the helper opens it.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Store, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Store, StoreError> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut store = Store { conn };
        migrations::migrate(&mut store.conn)?;
        store.close_dangling_presence()?;
        Ok(store)
    }

    pub fn schema_version(&self) -> Result<u32, StoreError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }
}

mod alerts;
mod mutations;
mod registry;
