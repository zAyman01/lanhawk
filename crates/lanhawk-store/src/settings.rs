//! User settings, kept as one JSON row.

use crate::{Store, StoreError};
use lanhawk_core::Settings;
use rusqlite::OptionalExtension;
use serde::{Serialize, de::DeserializeOwned};

const KEY: &str = "settings";

impl Store {
    /// Stored settings; defaults when missing or unreadable.
    pub fn settings(&self) -> Result<Settings, StoreError> {
        Ok(self.saved(KEY)?.unwrap_or_default())
    }

    pub fn set_settings(&mut self, s: &Settings) -> Result<(), StoreError> {
        self.save(KEY, s)
    }

    /// A value kept in the settings table; `None` when missing or unreadable.
    pub(crate) fn saved<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, StoreError> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?;
        Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
    }

    pub(crate) fn save<T: Serialize>(&mut self, key: &str, value: &T) -> Result<(), StoreError> {
        let json = serde_json::to_string(value).expect("plain data always serializes");
        self.conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
            (key, json),
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;
    use lanhawk_core::Settings;

    #[test]
    fn settings_default_roundtrip_and_garbage() {
        let mut s = Store::open_in_memory().unwrap();
        assert_eq!(s.settings().unwrap(), Settings::default());
        let want = Settings {
            probe_host: Some("router.lan".into()),
            speedtest_every_hours: Some(6),
            ..Settings::default()
        };
        s.set_settings(&want).unwrap();
        assert_eq!(s.settings().unwrap(), want);
        s.conn
            .execute("UPDATE settings SET value = 'nope'", [])
            .unwrap();
        assert_eq!(s.settings().unwrap(), Settings::default());
    }
}
