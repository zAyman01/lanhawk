use crate::{Store, StoreError, enum_from_sql, enum_to_sql};
use lanhawk_core::{ALERTS_REPLY_MAX, Alert, AlertKind, DeviceId, Timestamp};
use rusqlite::{Row, params};

const COLS: &str = "id, ts, device, kind, value, shown";

fn row_to_alert(r: &Row<'_>) -> rusqlite::Result<Alert> {
    Ok(Alert {
        id: r.get(0)?,
        ts: Timestamp(r.get(1)?),
        device: r.get::<_, Option<i64>>(2)?.map(DeviceId),
        kind: enum_from_sql(3, r.get(3)?)?,
        value: r.get(4)?,
        shown: r.get(5)?,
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
        self.insert_alert(Some(id), kind, None, at)
    }

    /// An alert about the network. What `value` means depends on `kind`.
    pub fn record_network_alert(
        &mut self,
        kind: AlertKind,
        value: Option<i64>,
        at: Timestamp,
    ) -> Result<Alert, StoreError> {
        self.insert_alert(None, kind, value, at)
    }

    fn insert_alert(
        &mut self,
        device: Option<DeviceId>,
        kind: AlertKind,
        value: Option<i64>,
        at: Timestamp,
    ) -> Result<Alert, StoreError> {
        self.conn.execute(
            "INSERT INTO alerts (ts, device, kind, value) VALUES (?1, ?2, ?3, ?4)",
            params![at.0, device.map(|d| d.0), enum_to_sql(&kind), value],
        )?;
        Ok(Alert {
            id: self.conn.last_insert_rowid(),
            ts: at,
            device,
            kind,
            value,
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

    /// Alerts raised in `[from, to]`, newest first, at most
    /// `ALERTS_REPLY_MAX`.
    pub fn alerts(&self, from: Timestamp, to: Timestamp) -> Result<Vec<Alert>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLS} FROM alerts WHERE ts >= ?1 AND ts <= ?2 \
             ORDER BY ts DESC, id DESC LIMIT ?3"
        ))?;
        let rows = stmt.query_map(params![from.0, to.0, ALERTS_REPLY_MAX as i64], row_to_alert)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Alerts raised while no app was there to show them, oldest first, at
    /// most [`UNSHOWN_ALERTS_MAX`] of them.
    pub fn unshown_alerts(&self) -> Result<Vec<Alert>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {COLS} FROM alerts WHERE shown = 0 ORDER BY ts, id LIMIT ?1"
        ))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_alerts_have_a_value_and_no_device() {
        let mut s = Store::open_in_memory().unwrap();
        let a = s
            .record_network_alert(AlertKind::InternetBack, Some(90_000), Timestamp(5))
            .unwrap();
        assert_eq!((a.device, a.value), (None, Some(90_000)));
        assert_eq!(
            s.alerts(Timestamp(0), Timestamp(9)).unwrap(),
            std::slice::from_ref(&a)
        );
        assert_eq!(s.unshown_alerts().unwrap(), [a]);
    }

    #[test]
    fn alerts_of_a_period_newest_first() {
        let mut s = Store::open_in_memory().unwrap();
        for t in [1, 5, 9, 20] {
            s.record_network_alert(AlertKind::InternetDown, None, Timestamp(t))
                .unwrap();
        }
        let got = s.alerts(Timestamp(5), Timestamp(9)).unwrap();
        assert_eq!(got.iter().map(|a| a.ts.0).collect::<Vec<_>>(), [9, 5]);
    }

    #[test]
    fn a_long_list_of_alerts_keeps_the_newest() {
        let mut s = Store::open_in_memory().unwrap();
        let all = ALERTS_REPLY_MAX as i64 + 2;
        for t in 1..=all {
            s.record_network_alert(AlertKind::InternetDown, None, Timestamp(t))
                .unwrap();
        }
        let got = s.alerts(Timestamp(0), Timestamp(all)).unwrap();
        assert_eq!(got.len(), ALERTS_REPLY_MAX);
        assert_eq!((got[0].ts.0, got.last().unwrap().ts.0), (all, 3));
    }
}
