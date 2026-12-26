//! Times without internet, detected by the helper's probes.

use crate::{Store, StoreError, enum_from_sql, enum_to_sql};
use lanhawk_core::{OUTAGES_REPLY_MAX, Outage, OutageScope, Timestamp};
use rusqlite::{Row, params};

const COLS: &str = r#"id, start, "end", scope"#;

fn row_to_outage(r: &Row<'_>) -> rusqlite::Result<Outage> {
    Ok(Outage {
        id: r.get(0)?,
        start: Timestamp(r.get(1)?),
        end: r.get::<_, Option<i64>>(2)?.map(Timestamp),
        scope: enum_from_sql(3, r.get(3)?)?,
    })
}

impl Store {
    pub fn begin_outage(
        &mut self,
        scope: OutageScope,
        start: Timestamp,
    ) -> Result<Outage, StoreError> {
        self.conn.execute(
            "INSERT INTO outages (start, scope) VALUES (?1, ?2)",
            params![start.0, enum_to_sql(&scope)],
        )?;
        Ok(Outage {
            id: self.conn.last_insert_rowid(),
            start,
            end: None,
            scope,
        })
    }

    pub fn end_outage(&mut self, id: i64, end: Timestamp) -> Result<Outage, StoreError> {
        Ok(self.conn.query_row(
            &format!(r#"UPDATE outages SET "end" = ?2 WHERE id = ?1 RETURNING {COLS}"#),
            params![id, end.0],
            row_to_outage,
        )?)
    }

    /// Outages overlapping `[from, to]`, newest first, at most
    /// `OUTAGES_REPLY_MAX`.
    pub fn outages(&self, from: Timestamp, to: Timestamp) -> Result<Vec<Outage>, StoreError> {
        let mut st = self.conn.prepare_cached(&format!(
            r#"SELECT {COLS} FROM outages WHERE start <= ?2 AND ("end" IS NULL OR "end" >= ?1)
               ORDER BY start DESC, id DESC LIMIT ?3"#
        ))?;
        let rows = st.query_map(
            params![from.0, to.0, OUTAGES_REPLY_MAX as i64],
            row_to_outage,
        )?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ends an outage left open by an unclean shutdown at the last probe, the
    /// last moment it is known to have lasted. Called on open.
    pub(crate) fn close_dangling_outages(&mut self) -> Result<(), StoreError> {
        self.conn.execute(
            r#"UPDATE outages SET "end" = max(start, coalesce((SELECT max(ts) FROM samples), 0))
               WHERE "end" IS NULL"#,
            [],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::Store;
    use crate::samples::tests::ping;
    use lanhawk_core::{OUTAGES_REPLY_MAX, Outage, OutageScope, Timestamp};

    #[test]
    fn outage_begins_and_ends() {
        let mut s = Store::open_in_memory().unwrap();
        let o = s
            .begin_outage(OutageScope::Internet, Timestamp(100))
            .unwrap();
        assert_eq!(s.outages(Timestamp(0), Timestamp(500)).unwrap(), [o]);
        let done = s.end_outage(o.id, Timestamp(400)).unwrap();
        assert_eq!(
            done,
            Outage {
                end: Some(Timestamp(400)),
                ..o
            }
        );
        assert_eq!(s.outages(Timestamp(0), Timestamp(500)).unwrap(), [done]);
    }

    #[test]
    fn outages_overlapping_the_range_newest_first() {
        let mut s = Store::open_in_memory().unwrap();
        for (start, end) in [(0, 10), (20, 60), (70, 80), (200, 210)] {
            let o = s
                .begin_outage(OutageScope::Router, Timestamp(start))
                .unwrap();
            s.end_outage(o.id, Timestamp(end)).unwrap();
        }
        let starts: Vec<_> = s
            .outages(Timestamp(50), Timestamp(100))
            .unwrap()
            .iter()
            .map(|o| o.start.0)
            .collect();
        assert_eq!(starts, [70, 20]);
    }

    #[test]
    fn a_long_list_of_outages_keeps_the_newest() {
        let mut s = Store::open_in_memory().unwrap();
        let all = OUTAGES_REPLY_MAX as i64 + 2;
        for t in 1..=all {
            let o = s.begin_outage(OutageScope::Internet, Timestamp(t)).unwrap();
            s.end_outage(o.id, Timestamp(t)).unwrap();
        }
        let got = s.outages(Timestamp(0), Timestamp(all)).unwrap();
        assert_eq!(got.len(), OUTAGES_REPLY_MAX);
        assert_eq!((got[0].start.0, got.last().unwrap().start.0), (all, 3));
    }

    #[test]
    fn crash_during_an_outage_ends_it_at_the_last_probe() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.db");
        {
            let mut s = Store::open(&path).unwrap();
            s.insert_samples(&[ping(90, "gateway", None), ping(300, "gateway", None)])
                .unwrap();
            let over = s.begin_outage(OutageScope::Router, Timestamp(40)).unwrap();
            s.end_outage(over.id, Timestamp(60)).unwrap();
            s.begin_outage(OutageScope::Router, Timestamp(100)).unwrap();
        }
        let s = Store::open(&path).unwrap();
        let all = s.outages(Timestamp(0), Timestamp(1_000)).unwrap();
        let ends: Vec<_> = all.iter().map(|o| o.end.unwrap().0).collect();
        assert_eq!(ends, [300, 60]);
    }
}
