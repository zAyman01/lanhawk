//! Forward-only migrations, versioned with `PRAGMA user_version`.

use rusqlite::Connection;

/// Index `i` holds the migration that moves the schema to version `i + 1`.
const MIGRATIONS: &[&str] = &[
    r#"
CREATE TABLE devices (
  id INTEGER PRIMARY KEY,
  mac TEXT NOT NULL UNIQUE,
  private_mac INTEGER NOT NULL,
  ip TEXT, hostname TEXT, vendor TEXT,
  device_type TEXT NOT NULL DEFAULT 'unknown',
  first_seen INTEGER NOT NULL, last_seen INTEGER NOT NULL,
  online INTEGER NOT NULL DEFAULT 0,
  label TEXT, pinned INTEGER NOT NULL DEFAULT 0, trusted INTEGER NOT NULL DEFAULT 0,
  merged_into INTEGER REFERENCES devices(id)
);
CREATE TABLE device_presence (
  device INTEGER NOT NULL REFERENCES devices(id),
  start INTEGER NOT NULL, "end" INTEGER
);
CREATE INDEX device_presence_device ON device_presence(device, start);
CREATE TABLE alerts (
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL,
  device INTEGER NOT NULL REFERENCES devices(id),
  kind TEXT NOT NULL, shown INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX alerts_device_ts ON alerts(device, ts);
"#,
    r#"
CREATE TABLE samples (
  ts INTEGER NOT NULL, target TEXT NOT NULL, kind TEXT NOT NULL,
  ms REAL, jitter_ms REAL, loss REAL
);
CREATE INDEX samples_ts ON samples(ts);
CREATE TABLE samples_hourly (
  start INTEGER NOT NULL, target TEXT NOT NULL, kind TEXT NOT NULL,
  count INTEGER NOT NULL, lost INTEGER NOT NULL,
  avg_ms REAL, min_ms REAL, max_ms REAL, avg_jitter_ms REAL,
  PRIMARY KEY (start, target, kind)
);
CREATE TABLE samples_daily (
  start INTEGER NOT NULL, target TEXT NOT NULL, kind TEXT NOT NULL,
  count INTEGER NOT NULL, lost INTEGER NOT NULL,
  avg_ms REAL, min_ms REAL, max_ms REAL, avg_jitter_ms REAL,
  PRIMARY KEY (start, target, kind)
);
CREATE TABLE speedtests (
  id INTEGER PRIMARY KEY, ts INTEGER NOT NULL,
  down_bps REAL NOT NULL, up_bps REAL NOT NULL,
  latency_ms REAL NOT NULL, loaded_latency_ms REAL NOT NULL,
  grade TEXT NOT NULL, server TEXT NOT NULL, trigger TEXT NOT NULL
);
CREATE INDEX speedtests_ts ON speedtests(ts);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
"#,
    r#"
CREATE TABLE apps (id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, name TEXT NOT NULL, path TEXT);
CREATE TABLE usage_hourly (
  hour INTEGER NOT NULL, app INTEGER NOT NULL REFERENCES apps(id),
  bytes_in INTEGER NOT NULL, bytes_out INTEGER NOT NULL, PRIMARY KEY (hour, app)
);
CREATE TABLE usage_daily (
  day INTEGER NOT NULL, app INTEGER NOT NULL REFERENCES apps(id),
  bytes_in INTEGER NOT NULL, bytes_out INTEGER NOT NULL, PRIMARY KEY (day, app)
);
"#,
    r#"
CREATE TABLE usage_device_hourly (
  hour INTEGER NOT NULL, device INTEGER NOT NULL REFERENCES devices(id),
  bytes_in INTEGER NOT NULL, bytes_out INTEGER NOT NULL, PRIMARY KEY (hour, device)
);
CREATE TABLE usage_device_daily (
  day INTEGER NOT NULL, device INTEGER NOT NULL REFERENCES devices(id),
  bytes_in INTEGER NOT NULL, bytes_out INTEGER NOT NULL, PRIMARY KEY (day, device)
);
CREATE TABLE router_counters (
  router TEXT NOT NULL, mac TEXT NOT NULL,
  rx INTEGER NOT NULL, tx INTEGER NOT NULL, PRIMARY KEY (router, mac)
);
CREATE TABLE router_polls (router TEXT PRIMARY KEY, at INTEGER NOT NULL);
"#,
];

pub(crate) fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let current: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current.max(0) as usize) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", (i + 1) as i64)?;
        tx.commit()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database file at schema `version`.
    fn open_at(path: &std::path::Path, version: usize) -> Connection {
        let mut conn = Connection::open(path).unwrap();
        for (i, sql) in MIGRATIONS.iter().take(version).enumerate() {
            let tx = conn.transaction().unwrap();
            tx.execute_batch(sql).unwrap();
            tx.pragma_update(None, "user_version", (i + 1) as i64)
                .unwrap();
            tx.commit().unwrap();
        }
        conn
    }

    #[test]
    fn upgrade_from_2_keeps_samples() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v2.db");
        open_at(&path, 2)
            .execute(
                "INSERT INTO samples (ts, target, kind, ms) VALUES (1, 'gateway', 'ping', 2.0)",
                [],
            )
            .unwrap();
        let s = crate::Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap() as usize, MIGRATIONS.len());
        let kept = s
            .samples(lanhawk_core::Timestamp(0), lanhawk_core::Timestamp(10))
            .unwrap();
        assert_eq!(kept.len(), 1);
    }

    #[test]
    fn migration_4_from_3() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("v3.db");
        open_at(&path, 3)
            .execute_batch(
                "INSERT INTO apps (id, key, name) VALUES (1, 'a', 'A'); \
                 INSERT INTO usage_daily VALUES (0, 1, 5, 6);",
            )
            .unwrap();
        let s = crate::Store::open(&path).unwrap();
        assert_eq!(s.schema_version().unwrap(), 4);
        let (apps, _) = s.usage_summary(lanhawk_core::Timestamp(0)).unwrap();
        assert_eq!((apps[0].bytes_in, apps[0].bytes_out), (5, 6));
        assert!(
            s.device_usage_summary(lanhawk_core::Timestamp(0))
                .unwrap()
                .is_empty()
        );
    }
}
