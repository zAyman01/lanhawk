use crate::{Store, StoreError};
use lanhawk_core::{Alert, AlertKind, DeviceId, Timestamp};
use rusqlite::{Row, params};

fn kind_str(k: AlertKind) -> &'static str {
    match k {
        AlertKind::NewDevice => "new_device",
        AlertKind::UntrustedOnline => "untrusted_online",
    }
}

fn row_to_alert(r: &Row<'_>) -> rusqlite::Result<Alert> {
    let kind: String = r.get(3)?;
    Ok(Alert {
        id: r.get(0)?,
        ts: Timestamp(r.get(1)?),
        device: DeviceId(r.get(2)?),
        kind: match kind.as_str() {
            "new_device" => AlertKind::NewDevice,
            _ => AlertKind::UntrustedOnline,
        },
        shown: r.get(4)?,
    })
}

/// Most alerts `unshown_alerts` returns at once; callers mark a batch shown
/// and ask again. Keeps one IPC reply well under the frame limit.
pub const UNSHOWN_ALERTS_MAX: usize = 500;

impl Store {
    pub fn record_alert(
        &mut self,
        id: DeviceId,
        kind: AlertKind,
        at: Timestamp,
    ) -> Result<Alert, StoreError> {
        self.conn.execute(
            "INSERT INTO alerts (ts, device, kind) VALUES (?1, ?2, ?3)",
            params![at.0, id.0, kind_str(kind)],
        )?;
        Ok(Alert {
            id: self.conn.last_insert_rowid(),
            ts: at,
            device: id,
            kind,
            shown: false,
        })
    }

    pub fn last_alert_at(&self, id: DeviceId) -> Result<Option<Timestamp>, StoreError> {
        let ts: Option<i64> = self.conn.query_row(
            "SELECT max(ts) FROM alerts WHERE device = ?1",
            [id.0],
            |r| r.get(0),
        )?;
        Ok(ts.map(Timestamp))
    }

    /// Alerts raised while no app was there to show them, oldest first, at
    /// most [`UNSHOWN_ALERTS_MAX`] of them.
    pub fn unshown_alerts(&self) -> Result<Vec<Alert>, StoreError> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, ts, device, kind, shown FROM alerts WHERE shown = 0 ORDER BY ts, id LIMIT ?1",
        )?;
        let rows = stmt.query_map([UNSHOWN_ALERTS_MAX as i64], row_to_alert)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn mark_alerts_shown(&mut self, ids: &[i64]) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        {
            let mut stmt = tx.prepare_cached("UPDATE alerts SET shown = 1 WHERE id = ?1")?;
            for id in ids {
                stmt.execute([id])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
