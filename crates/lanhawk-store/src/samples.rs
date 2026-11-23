//! Raw metric samples (spec 3.5, raw 7 days).

use crate::{Store, StoreError, enum_from_sql, enum_to_sql};
use lanhawk_core::{SAMPLES_REPLY_MAX, Sample, Timestamp};
use rusqlite::params;

impl Store {
    pub fn insert_samples(&mut self, samples: &[Sample]) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        {
            let mut st = tx.prepare_cached(
                "INSERT INTO samples (ts, target, kind, ms, jitter_ms, loss) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for s in samples {
                st.execute(params![
                    s.ts.0,
                    s.target,
                    enum_to_sql(&s.kind),
                    s.ms,
                    s.jitter_ms,
                    s.loss
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Samples with `from <= ts <= to`, oldest first. At most
    /// `SAMPLES_REPLY_MAX`; when more match, the newest are kept.
    pub fn samples(&self, from: Timestamp, to: Timestamp) -> Result<Vec<Sample>, StoreError> {
        let mut st = self.conn.prepare_cached(
            "SELECT ts, target, kind, ms, jitter_ms, loss FROM samples \
             WHERE ts >= ?1 AND ts <= ?2 ORDER BY ts DESC, rowid DESC LIMIT ?3",
        )?;
        let mut rows = st
            .query_map(params![from.0, to.0, SAMPLES_REPLY_MAX as i64], |r| {
                Ok(Sample {
                    ts: Timestamp(r.get(0)?),
                    target: r.get(1)?,
                    kind: enum_from_sql(2, r.get(2)?)?,
                    ms: r.get(3)?,
                    jitter_ms: r.get(4)?,
                    loss: r.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.reverse();
        Ok(rows)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::Store;
    use lanhawk_core::{SAMPLES_REPLY_MAX, Sample, SampleKind, Timestamp};

    pub(crate) fn ping(ts: i64, target: &str, ms: Option<f64>) -> Sample {
        Sample {
            ts: Timestamp(ts),
            target: target.into(),
            kind: SampleKind::Ping,
            ms,
            jitter_ms: ms.map(|_| 1.0),
            loss: Some(0.0),
        }
    }

    #[test]
    fn samples_roundtrip_and_range() {
        let mut s = Store::open_in_memory().unwrap();
        let rows = vec![
            ping(10, "gateway", Some(3.0)),
            ping(20, "gateway", None),
            ping(30, "8.8.8.8", Some(9.5)),
        ];
        s.insert_samples(&rows).unwrap();
        let got = s.samples(Timestamp(15), Timestamp(30)).unwrap();
        assert_eq!(got, rows[1..].to_vec());
    }

    #[test]
    fn samples_range_keeps_newest_4000() {
        let mut s = Store::open_in_memory().unwrap();
        let rows: Vec<Sample> = (0..4100).map(|t| ping(t, "gateway", Some(1.0))).collect();
        s.insert_samples(&rows).unwrap();
        let got = s.samples(Timestamp(0), Timestamp(10_000)).unwrap();
        assert_eq!(got.len(), SAMPLES_REPLY_MAX);
        assert_eq!(got[0].ts, Timestamp(100));
        assert_eq!(got.last().unwrap().ts, Timestamp(4099));
    }
}
