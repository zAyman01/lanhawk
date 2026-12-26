//! User settings, kept as one JSON row.

use crate::{Store, StoreError};
use lanhawk_core::{GatewayInfo, Settings};
use rusqlite::OptionalExtension;
use serde::{Serialize, de::DeserializeOwned};
use std::collections::HashMap;

const KEY: &str = "settings";
const NETWORKS_KEY: &str = "networks";

impl Store {
    /// Stored settings; defaults when missing or unreadable.
    pub fn settings(&self) -> Result<Settings, StoreError> {
        Ok(self.saved(KEY)?.unwrap_or_default())
    }

    pub fn set_settings(&mut self, s: &Settings) -> Result<(), StoreError> {
        self.save(KEY, s)
    }

    /// Which networks the user lets Lanhawk scan, by their gateway. Unreadable
    /// answers are none, so the user is asked again.
    pub fn network_answers(&self) -> Result<HashMap<GatewayInfo, bool>, StoreError> {
        let saved: Option<Vec<_>> = self.saved(NETWORKS_KEY)?;
        Ok(saved.unwrap_or_default().into_iter().collect())
    }

    pub fn set_network_answer(
        &mut self,
        gateway: GatewayInfo,
        scan: bool,
    ) -> Result<(), StoreError> {
        let mut answers = self.network_answers()?;
        answers.insert(gateway, scan);
        // A list: JSON has no maps with such keys.
        self.save(NETWORKS_KEY, &answers.iter().collect::<Vec<_>>())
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
    use lanhawk_core::{GatewayInfo, Mac, Settings};
    use std::collections::HashMap;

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

    #[test]
    fn network_answers_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("t.db");
        let gw = |mac, ip: &str| GatewayInfo {
            ip: ip.parse().unwrap(),
            mac: Mac([2, 0, 0, 0, 0, mac]),
        };
        let (home, work, vlan) = (
            gw(1, "192.168.1.1"),
            gw(2, "192.168.1.1"),
            gw(2, "10.0.0.1"),
        );
        {
            let mut s = Store::open(&db).unwrap();
            assert!(s.network_answers().unwrap().is_empty());
            s.set_network_answer(home, false).unwrap();
            s.set_network_answer(home, true).unwrap();
            s.set_network_answer(work, false).unwrap();
        }
        let s = Store::open(&db).unwrap();
        let answers = s.network_answers().unwrap();
        assert_eq!(answers, HashMap::from([(home, true), (work, false)]));
        assert_eq!(answers.get(&vlan), None);
        assert_eq!(s.settings().unwrap(), Settings::default());
        s.conn
            .execute("UPDATE settings SET value = 'nope'", [])
            .unwrap();
        assert!(s.network_answers().unwrap().is_empty());
    }
}
