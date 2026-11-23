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
