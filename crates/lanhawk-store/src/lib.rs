//! SQLite store: migrations, presence history, alerts. Owned by the helper.

mod devices;
mod migrations;
mod presence;

use lanhawk_core::{AppId, DeviceId};
use rusqlite::Connection;
use std::path::Path;

pub use alerts::UNSHOWN_ALERTS_MAX;
pub use presence::Interval;
pub use router::DeviceHour;

/// Stores a unit enum as its serde (snake_case) name.
pub(crate) fn enum_to_sql<T: serde::Serialize>(v: &T) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        other => unreachable!("not a unit enum: {other:?}"),
    }
}

pub(crate) fn enum_from_sql<T: serde::de::DeserializeOwned>(
    col: usize,
    s: String,
) -> rusqlite::Result<T> {
    serde_json::from_value(serde_json::Value::String(s)).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, Box::new(e))
    })
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error("device {0:?} not found")]
    NotFound(DeviceId),
    #[error("app {0:?} not found")]
    AppNotFound(AppId),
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
        store.close_dangling_outages()?;
        Ok(store)
    }

    pub fn schema_version(&self) -> Result<u32, StoreError> {
        Ok(self
            .conn
            .pragma_query_value(None, "user_version", |r| r.get(0))?)
    }
}

mod alerts;
mod internet;
mod mutations;
mod outages;
mod registry;
mod rollups;
mod router;
mod samples;
mod settings;
mod speedtests;
mod usage;
