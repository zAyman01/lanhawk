use crate::{Store, StoreError};
use lanhawk_core::{DeviceId, Timestamp};
use rusqlite::params;

/// An online interval. `None` end means still online.
pub type Interval = (Timestamp, Option<Timestamp>);

impl Store {
    /// Online intervals overlapping `[from, to]`, oldest first.
    pub fn presence(
        &self,
        id: DeviceId,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Vec<Interval>, StoreError> {
        let mut stmt = self.conn.prepare_cached(
            r#"SELECT start, "end" FROM device_presence
               WHERE device = ?1 AND start <= ?3 AND ("end" IS NULL OR "end" >= ?2)
               ORDER BY start"#,
        )?;
        let rows = stmt.query_map(params![id.0, from.0, to.0], |r| {
            Ok((
                Timestamp(r.get(0)?),
                r.get::<_, Option<i64>>(1)?.map(Timestamp),
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Closes intervals left open by an unclean shutdown at each device's last
    /// sighting, and marks every device offline. Called on open.
    pub fn close_dangling_presence(&mut self) -> Result<usize, StoreError> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            r#"UPDATE device_presence
               SET "end" = (SELECT last_seen FROM devices WHERE id = device)
               WHERE "end" IS NULL"#,
            [],
        )?;
        tx.execute("UPDATE devices SET online = 0 WHERE online = 1", [])?;
        tx.commit()?;
        Ok(n)
    }
}
