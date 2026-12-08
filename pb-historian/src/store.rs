//! The SQLite side of the historian: schema, inserts, tier maintenance and queries.
//!
//! Everything here is synchronous and takes the current time as an argument, so tests can
//! drive days of maintenance in milliseconds. [`crate::Historian`] owns the threads.
//!
//! Every statement that touches a big table is keyed by tag first (the primary keys are
//! `(tag, ts)`), so maintenance never scans other points' rows.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{params, Connection, OptionalExtension};

use crate::codec;
use crate::LoggingConfig;

pub const MINUTE: i64 = 60_000;
pub const HOUR: i64 = 3_600_000;
pub const DAY: i64 = 24 * HOUR;
/// 1-minute rollups are kept this long (older long-range charts use 1-hour rollups, and
/// zoomed-in views of old data decode the compressed blocks).
pub const R1M_KEEP: i64 = 31 * DAY;
/// Most hour-blocks compacted in one maintenance pass (keeps each pass short).
const COMPACT_PER_PASS: usize = 2000;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS tags(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE IF NOT EXISTS raw(tag INTEGER NOT NULL, ts INTEGER NOT NULL, v REAL NOT NULL, PRIMARY KEY(tag, ts)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS blocks(tag INTEGER NOT NULL, hour INTEGER NOT NULL, n INTEGER NOT NULL, t0 INTEGER NOT NULL, t1 INTEGER NOT NULL,
    vmin REAL NOT NULL, vmax REAL NOT NULL, data BLOB NOT NULL, PRIMARY KEY(tag, hour)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS r1m(tag INTEGER NOT NULL, ts INTEGER NOT NULL, vmin REAL NOT NULL, vmax REAL NOT NULL, vsum REAL NOT NULL, n INTEGER NOT NULL, PRIMARY KEY(tag, ts)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS r1h(tag INTEGER NOT NULL, ts INTEGER NOT NULL, vmin REAL NOT NULL, vmax REAL NOT NULL, vsum REAL NOT NULL, n INTEGER NOT NULL, PRIMARY KEY(tag, ts)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS meta(k TEXT PRIMARY KEY, v TEXT NOT NULL);
";

fn e(err: rusqlite::Error) -> String {
    err.to_string()
}

fn floor(t: i64, step: i64) -> i64 {
    t.div_euclid(step) * step
}

pub struct Store {
    conn: Connection,
    tags: HashMap<String, i64>,
}

impl Store {
    /// Open (creating if needed) a historian database.
    pub fn open(path: &Path) -> Result<Store, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|err| format!("{}: {err}", dir.display()))?;
        }
        Self::init(Connection::open(path).map_err(e)?)
    }

    /// A private in-memory database (tests).
    pub fn open_memory() -> Result<Store, String> {
        Self::init(Connection::open_in_memory().map_err(e)?)
    }

    fn init(conn: Connection) -> Result<Store, String> {
        // auto_vacuum only takes effect before the first table exists.
        conn.execute_batch("PRAGMA auto_vacuum=INCREMENTAL; PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;")
            .map_err(e)?;
        conn.execute_batch(SCHEMA).map_err(e)?;
        Ok(Store { conn, tags: HashMap::new() })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Id of a known tag (looked up in the database on a cache miss; misses are not cached).
    pub fn tag(&mut self, name: &str) -> Option<i64> {
        if let Some(&id) = self.tags.get(name) {
            return Some(id);
        }
        let id: Option<i64> = self.conn.query_row("SELECT id FROM tags WHERE name=?1", [name], |r| r.get(0)).optional().ok().flatten();
        if let Some(id) = id {
            self.tags.insert(name.to_string(), id);
        }
        id
    }

    fn tag_or_create(&mut self, name: &str) -> Result<i64, String> {
        if let Some(id) = self.tag(name) {
            return Ok(id);
        }
        self.conn.execute("INSERT OR IGNORE INTO tags(name) VALUES (?1)", [name]).map_err(e)?;
        self.tag(name).ok_or_else(|| format!("tag {name} vanished"))
    }

    /// Every tag `(id, name)`.
    pub fn all_tags(&self) -> Vec<(i64, String)> {
        let Ok(mut st) = self.conn.prepare_cached("SELECT id, name FROM tags ORDER BY name") else { return Vec::new() };
        st.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map(|it| it.flatten().collect()).unwrap_or_default()
    }

    pub fn meta(&self, k: &str) -> Option<String> {
        self.conn.query_row("SELECT v FROM meta WHERE k=?1", [k], |r| r.get(0)).optional().ok().flatten()
    }

    fn meta_i64(&self, k: &str) -> i64 {
        self.meta(k).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    pub fn set_meta(&self, k: &str, v: &str) -> Result<(), String> {
        self.conn.execute("INSERT OR REPLACE INTO meta(k, v) VALUES (?1, ?2)", [k, v]).map(|_| ()).map_err(e)
    }

    /// Write a batch of samples `(point, ms, value)` in one transaction. Non-finite values are
    /// skipped; a second sample at the same millisecond replaces the first.
    pub fn insert(&mut self, rows: &[(String, i64, f64)]) -> Result<usize, String> {
        let mut ids = Vec::with_capacity(rows.len());
        for (name, _, _) in rows {
            ids.push(self.tag_or_create(name)?);
        }
        let tx = self.conn.transaction().map_err(e)?;
        let mut n = 0;
        {
            let mut st = tx.prepare_cached("INSERT OR REPLACE INTO raw(tag, ts, v) VALUES (?1, ?2, ?3)").map_err(e)?;
            for ((_, ts, v), id) in rows.iter().zip(ids) {
                if v.is_finite() {
                    st.execute(params![id, ts, v]).map_err(e)?;
                    n += 1;
                }
            }
        }
        tx.commit().map_err(e)?;
        Ok(n)
    }

    /// One maintenance pass: roll up finished minutes and hours, compress raw hours older than
    /// `raw_hours`, apply retention and the size cap.
    pub fn maintain(&mut self, now: i64, cfg: &LoggingConfig) -> Result<(), String> {
        let tags: Vec<i64> = self.all_tags().into_iter().map(|t| t.0).collect();
        self.rollup_minutes(&tags, now)?;
        self.rollup_hours(&tags)?;
        self.compact(&tags, now - cfg.raw_hours as i64 * HOUR)?;
        self.retention(&tags, now, cfg)?;
        if cfg.max_mb > 0 {
            self.size_cap(&tags, cfg.max_mb as u64 * 1024 * 1024)?;
        }
        Ok(())
    }

    fn rollup_minutes(&mut self, tags: &[i64], now: i64) -> Result<(), String> {
        let end = floor(now - 5_000, MINUTE);
        let mut wm = self.meta_i64("wm_1m");
        if wm == 0 {
            let first: Option<i64> = self.conn.query_row("SELECT min(ts) FROM raw", [], |r| r.get(0)).map_err(e)?;
            match first {
                Some(f) => wm = floor(f, MINUTE),
                None => return Ok(()),
            }
        }
        if end <= wm {
            return Ok(());
        }
        // At most a day per pass so a long-idle database catches up in steps.
        let end = end.min(wm + DAY);
        let tx = self.conn.transaction().map_err(e)?;
        {
            let mut st = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO r1m(tag, ts, vmin, vmax, vsum, n)
                     SELECT tag, (ts / 60000) * 60000, min(v), max(v), sum(v), count(*) FROM raw
                     WHERE tag = ?1 AND ts >= ?2 AND ts < ?3 GROUP BY ts / 60000",
                )
                .map_err(e)?;
            for t in tags {
                st.execute(params![t, wm, end]).map_err(e)?;
            }
            tx.execute("INSERT OR REPLACE INTO meta(k, v) VALUES ('wm_1m', ?1)", [end.to_string()]).map_err(e)?;
        }
        tx.commit().map_err(e)
    }

    fn rollup_hours(&mut self, tags: &[i64]) -> Result<(), String> {
        let end = floor(self.meta_i64("wm_1m"), HOUR);
        let mut wm = self.meta_i64("wm_1h");
        if wm == 0 {
            let first: Option<i64> = self.conn.query_row("SELECT min(ts) FROM r1m", [], |r| r.get(0)).map_err(e)?;
            match first {
                Some(f) => wm = floor(f, HOUR),
                None => return Ok(()),
            }
        }
        if end <= wm {
            return Ok(());
        }
        let tx = self.conn.transaction().map_err(e)?;
        {
            let mut st = tx
                .prepare_cached(
                    "INSERT OR REPLACE INTO r1h(tag, ts, vmin, vmax, vsum, n)
                     SELECT tag, (ts / 3600000) * 3600000, min(vmin), max(vmax), sum(vsum), sum(n) FROM r1m
                     WHERE tag = ?1 AND ts >= ?2 AND ts < ?3 GROUP BY ts / 3600000",
                )
                .map_err(e)?;
            for t in tags {
                st.execute(params![t, wm, end]).map_err(e)?;
            }
            tx.execute("INSERT OR REPLACE INTO meta(k, v) VALUES ('wm_1h', ?1)", [end.to_string()]).map_err(e)?;
        }
        tx.commit().map_err(e)
    }

    /// Move raw hours that end before `cutoff` into compressed blocks.
    fn compact(&mut self, tags: &[i64], cutoff: i64) -> Result<(), String> {
        let cutoff = floor(cutoff, HOUR);
        let mut done = 0;
        for &t in tags {
            loop {
                if done >= COMPACT_PER_PASS {
                    return Ok(());
                }
                let first: Option<i64> = self.conn.query_row("SELECT min(ts) FROM raw WHERE tag=?1", [t], |r| r.get(0)).map_err(e)?;
                let Some(first) = first else { break };
                let hour = floor(first, HOUR);
                if hour + HOUR > cutoff {
                    break;
                }
                self.compact_hour(t, hour)?;
                done += 1;
            }
        }
        Ok(())
    }

    fn compact_hour(&mut self, tag: i64, hour: i64) -> Result<(), String> {
        let tx = self.conn.transaction().map_err(e)?;
        {
            let mut rows: Vec<(i64, f64)> = {
                let mut st = tx.prepare_cached("SELECT ts, v FROM raw WHERE tag=?1 AND ts>=?2 AND ts<?3 ORDER BY ts").map_err(e)?;
                let it = st.query_map(params![tag, hour, hour + HOUR], |r| Ok((r.get(0)?, r.get(1)?))).map_err(e)?;
                it.flatten().collect()
            };
            let old: Option<(i64, Vec<u8>)> = tx
                .query_row("SELECT n, data FROM blocks WHERE tag=?1 AND hour=?2", params![tag, hour], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
                .map_err(e)?;
            if let Some((n, data)) = old {
                // Late raw rows for an hour already compressed: merge, raw wins on equal times.
                let mut merged = codec::decode(&data, n as usize);
                merged.retain(|(t, _)| rows.binary_search_by_key(t, |r| r.0).is_err());
                merged.extend(rows);
                merged.sort_by_key(|r| r.0);
                rows = merged;
            }
            if !rows.is_empty() {
                let (lo, hi) = rows.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), r| (lo.min(r.1), hi.max(r.1)));
                tx.execute(
                    "INSERT OR REPLACE INTO blocks(tag, hour, n, t0, t1, vmin, vmax, data) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![tag, hour, rows.len() as i64, rows[0].0, rows[rows.len() - 1].0, lo, hi, codec::encode(&rows)],
                )
                .map_err(e)?;
            }
            tx.execute("DELETE FROM raw WHERE tag=?1 AND ts>=?2 AND ts<?3", params![tag, hour, hour + HOUR]).map_err(e)?;
        }
        tx.commit().map_err(e)
    }

    fn retention(&mut self, tags: &[i64], now: i64, cfg: &LoggingConfig) -> Result<(), String> {
        let blocks_before = now - cfg.compressed_days as i64 * DAY;
        let r1m_before = now - R1M_KEEP.min(cfg.rollup_days as i64 * DAY);
        let r1h_before = now - cfg.rollup_days as i64 * DAY;
        let tx = self.conn.transaction().map_err(e)?;
        for &t in tags {
            tx.execute("DELETE FROM blocks WHERE tag=?1 AND hour<?2", params![t, floor(blocks_before, HOUR)]).map_err(e)?;
            tx.execute("DELETE FROM r1m WHERE tag=?1 AND ts<?2", params![t, r1m_before]).map_err(e)?;
            tx.execute("DELETE FROM r1h WHERE tag=?1 AND ts<?2", params![t, r1h_before]).map_err(e)?;
        }
        tx.commit().map_err(e)?;
        let _ = self.conn.execute_batch("PRAGMA incremental_vacuum(2000);");
        Ok(())
    }

    /// Bytes in use (file pages minus free pages).
    pub fn used_bytes(&self) -> u64 {
        let q = |p: &str| self.conn.query_row(&format!("PRAGMA {p}"), [], |r| r.get::<_, i64>(0)).unwrap_or(0);
        ((q("page_count") - q("freelist_count")).max(0) * q("page_size")) as u64
    }

    /// Drop the oldest compressed day (then the oldest 1-minute rollup day) until under `cap`.
    fn size_cap(&mut self, tags: &[i64], cap: u64) -> Result<(), String> {
        for _ in 0..365 {
            if self.used_bytes() <= cap {
                break;
            }
            let oldest: Option<i64> = self.conn.query_row("SELECT min(hour) FROM blocks", [], |r| r.get(0)).map_err(e)?;
            let (table, col, from) = match oldest {
                Some(h) => ("blocks", "hour", h),
                None => match self.conn.query_row("SELECT min(ts) FROM r1m", [], |r| r.get::<_, Option<i64>>(0)).map_err(e)? {
                    Some(t) => ("r1m", "ts", t),
                    None => break,
                },
            };
            for &t in tags {
                self.conn.execute(&format!("DELETE FROM {table} WHERE tag=?1 AND {col}<?2"), params![t, from + DAY]).map_err(e)?;
            }
        }
        let _ = self.conn.execute_batch("PRAGMA incremental_vacuum;");
        Ok(())
    }

    /// Every stored sample of `tag` in `[from, to)`, time order, at most `cap`: compressed blocks
    /// first, then raw rows.
    pub fn samples_tag(&self, tag: i64, from: i64, to: i64, cap: usize) -> Result<Vec<(i64, f64)>, String> {
        let mut out = Vec::new();
        {
            let mut st = self.conn.prepare_cached("SELECT n, data FROM blocks WHERE tag=?1 AND hour>=?2 AND hour<?3 ORDER BY hour").map_err(e)?;
            let it = st.query_map(params![tag, floor(from, HOUR), to], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))).map_err(e)?;
            for (n, data) in it.flatten() {
                out.extend(codec::decode(&data, n as usize).into_iter().filter(|(t, _)| *t >= from && *t < to));
                if out.len() >= cap {
                    out.truncate(cap);
                    return Ok(out);
                }
            }
        }
        let mut st = self.conn.prepare_cached("SELECT ts, v FROM raw WHERE tag=?1 AND ts>=?2 AND ts<?3 ORDER BY ts LIMIT ?4").map_err(e)?;
        let rows = st.query_map(params![tag, from, to, (cap - out.len()) as i64], |r| Ok((r.get(0)?, r.get(1)?))).map_err(e)?;
        let raw: Vec<(i64, f64)> = rows.flatten().collect();
        // Blocks and raw never overlap in time except for late rows; keep order regardless.
        let sorted = out.last().map(|l| raw.first().is_none_or(|r| r.0 > l.0)).unwrap_or(true);
        out.extend(raw);
        if !sorted {
            out.sort_by_key(|r| r.0);
        }
        Ok(out)
    }

    fn rolled(&self, table: &str, tag: i64, from: i64, to: i64, step: i64) -> Result<Vec<(i64, f64)>, String> {
        let mut st = self
            .conn
            .prepare_cached(&format!("SELECT ts, vmin, vmax FROM {table} WHERE tag=?1 AND ts>=?2 AND ts<?3 ORDER BY ts"))
            .map_err(e)?;
        let it = st.query_map(params![tag, floor(from, step), to], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?))).map_err(e)?;
        let mut out = Vec::new();
        for (t, lo, hi) in it.flatten() {
            // Min at the start of the bucket, max in its middle: spikes stay visible.
            out.push((t.max(from), lo));
            if hi != lo {
                out.push(((t + step / 2).max(from), hi));
            }
        }
        Ok(out)
    }

    /// Chart query: `point` over `[from, to)`, at most about `max` rows. Long ranges read the
    /// rollups (plus newer data not rolled up yet); short ranges read the samples.
    pub fn query(&mut self, point: &str, from: i64, to: i64, max: usize, now: i64) -> Result<Vec<(i64, f64)>, String> {
        let Some(tag) = self.tag(point) else { return Ok(Vec::new()) };
        let max = max.clamp(4, 100_000);
        let per = (to - from).max(1) / (max as i64 / 2).max(1);
        let wm_1m = self.meta_i64("wm_1m");
        let wm_1h = self.meta_i64("wm_1h");
        let mut rows = Vec::new();
        if per >= HOUR && wm_1h > from {
            rows = self.rolled("r1h", tag, from, wm_1h.min(to), HOUR)?;
            rows.extend(self.rolled("r1m", tag, wm_1h.max(from), wm_1m.min(to), MINUTE)?);
            rows.extend(self.samples_tag(tag, wm_1m.max(from), to, 2_000_000)?);
        } else if per >= MINUTE && wm_1m > from && from >= now - R1M_KEEP {
            rows = self.rolled("r1m", tag, from, wm_1m.min(to), MINUTE)?;
            rows.extend(self.samples_tag(tag, wm_1m.max(from), to, 2_000_000)?);
        }
        if rows.is_empty() {
            rows = self.samples_tag(tag, from, to, 5_000_000)?;
        }
        if rows.is_empty() && per >= MINUTE {
            // Samples already past retention: fall back to whatever rollups are left.
            rows = self.rolled("r1h", tag, from, to, HOUR)?;
        }
        Ok(downsample(&rows, max))
    }

    /// Oldest and newest stored time over every tier (0, 0 when empty).
    pub fn span(&self) -> (i64, i64) {
        let q = |sql: &str| self.conn.query_row(sql, [], |r| r.get::<_, Option<i64>>(0)).ok().flatten();
        let oldest = [q("SELECT min(ts) FROM r1h"), q("SELECT min(t0) FROM blocks"), q("SELECT min(ts) FROM raw")].into_iter().flatten().min();
        let newest = [q("SELECT max(ts) FROM raw"), q("SELECT max(t1) FROM blocks")].into_iter().flatten().max();
        (oldest.unwrap_or(0), newest.unwrap_or(0))
    }

    /// Checkpoint the WAL into the main file (keeps the -wal file small).
    pub fn checkpoint(&self) {
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
}

/// Reduce to about `max` rows: keep everything when short enough, else split into `max / 2`
/// buckets and keep each bucket's min and max in time order.
pub fn downsample(v: &[(i64, f64)], max: usize) -> Vec<(i64, f64)> {
    if v.len() <= max {
        return v.to_vec();
    }
    let buckets = (max / 2).max(1);
    let per = v.len().div_ceil(buckets);
    let mut out = Vec::with_capacity(max + 2);
    for chunk in v.chunks(per) {
        let (mut lo, mut hi) = (chunk[0], chunk[0]);
        for &s in chunk {
            if s.1 < lo.1 {
                lo = s;
            }
            if s.1 > hi.1 {
                hi = s;
            }
        }
        let (a, b) = if lo.0 <= hi.0 { (lo, hi) } else { (hi, lo) };
        out.push(a);
        if b != a {
            out.push(b);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_767_225_600_000; // 2026-01-01 00:00 UTC

    fn cfg() -> LoggingConfig {
        LoggingConfig::default()
    }

    fn fill(s: &mut Store, name: &str, from: i64, to: i64, step: i64) {
        let rows: Vec<(String, i64, f64)> = (0..).map(|i| from + i * step).take_while(|t| *t < to).map(|t| (name.to_string(), t, ((t - from) / step) as f64)).collect();
        for chunk in rows.chunks(10_000) {
            s.insert(chunk).unwrap();
        }
    }

    fn count(s: &Store, sql: &str) -> i64 {
        s.conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn insert_skips_non_finite_and_replaces_same_ms() {
        let mut s = Store::open_memory().unwrap();
        let n = s.insert(&[("a".into(), T0, 1.0), ("a".into(), T0, 2.0), ("a".into(), T0 + 1, f64::NAN)]).unwrap();
        assert_eq!(n, 2);
        assert_eq!(s.query("a", T0, T0 + 10, 100, T0).unwrap(), vec![(T0, 2.0)]);
        assert!(s.query("missing", T0, T0 + 10, 100, T0).unwrap().is_empty());
    }

    #[test]
    fn tiers_roll_up_compress_and_expire() {
        let mut s = Store::open_memory().unwrap();
        // Three days of one sample every 10 s.
        let end = T0 + 3 * DAY;
        fill(&mut s, "p", T0, end, 10_000);
        let total = 3 * DAY / 10_000;
        let c = cfg();
        // Catch up the rollups (a day per pass) and compress everything older than 48 h.
        for _ in 0..5 {
            s.maintain(end + MINUTE, &c).unwrap();
        }
        assert_eq!(count(&s, "SELECT count(*) FROM r1m"), 3 * 24 * 60, "every finished minute rolled up");
        assert_eq!(count(&s, "SELECT sum(n) FROM r1m"), total);
        assert_eq!(count(&s, "SELECT count(*) FROM r1h"), 3 * 24);
        assert_eq!(count(&s, "SELECT count(*) FROM blocks"), 24, "first day compressed, one block per hour");
        assert_eq!(count(&s, "SELECT count(*) FROM raw"), total - DAY / 10_000);
        // Full resolution survives compression exactly.
        let tag = s.tag("p").unwrap();
        let all = s.samples_tag(tag, T0, end, usize::MAX).unwrap();
        assert_eq!(all.len() as i64, total);
        assert!(all.windows(2).all(|w| w[1].0 - w[0].0 == 10_000));
        assert_eq!(all[8640].1, 8640.0, "first raw sample after the compressed day");
        // Compressed day is much smaller than its raw rows would be.
        let blob: i64 = count(&s, "SELECT sum(length(data)) FROM blocks");
        assert!(blob < 8640 * 4, "compressed {blob} bytes for 8640 samples");

        // 91 days on, blocks are gone, rollups of an hour remain (2 years).
        let later = end + 91 * DAY;
        s.maintain(later, &c).unwrap();
        assert_eq!(count(&s, "SELECT count(*) FROM blocks"), 0);
        assert_eq!(count(&s, "SELECT count(*) FROM r1m"), 0, "1-minute rollups kept a month");
        assert_eq!(count(&s, "SELECT count(*) FROM r1h"), 72);
        let year = s.query("p", T0, end, 200, later).unwrap();
        assert!(!year.is_empty(), "old ranges fall back to hourly rollups");
    }

    #[test]
    fn query_picks_resolution_and_keeps_spikes() {
        let mut s = Store::open_memory().unwrap();
        let end = T0 + 2 * DAY;
        fill(&mut s, "p", T0, end, 1000);
        s.insert(&[("p".into(), T0 + DAY + 1, 1e9)]).unwrap();
        for _ in 0..4 {
            s.maintain(end, &cfg()).unwrap();
        }
        // Two days at 500 points: hourly buckets would be coarser than ~2 rows per bucket,
        // so this reads the 1-minute rollups.
        let q = s.query("p", T0, end, 500, end).unwrap();
        assert!(q.len() <= 502, "{}", q.len());
        assert!(q.iter().any(|r| r.1 == 1e9), "spike survives rollup + downsampling");
        assert!(q.windows(2).all(|w| w[0].0 <= w[1].0));
        // Ten minutes: raw samples.
        let q = s.query("p", T0 + DAY, T0 + DAY + 600_000, 2000, end).unwrap();
        assert_eq!(q.len(), 601, "600 one-second samples plus the spike");
    }

    #[test]
    fn late_rows_merge_into_an_existing_block() {
        let mut s = Store::open_memory().unwrap();
        fill(&mut s, "p", T0, T0 + HOUR, 60_000);
        s.maintain(T0 + 3 * DAY, &cfg()).unwrap();
        assert_eq!(count(&s, "SELECT count(*) FROM blocks"), 1);
        s.insert(&[("p".into(), T0 + 30_000, -1.0)]).unwrap();
        s.maintain(T0 + 3 * DAY, &cfg()).unwrap();
        let tag = s.tag("p").unwrap();
        let all = s.samples_tag(tag, T0, T0 + HOUR, usize::MAX).unwrap();
        assert_eq!(all.len(), 61);
        assert_eq!(all[1], (T0 + 30_000, -1.0));
        assert_eq!(count(&s, "SELECT count(*) FROM raw"), 0);
    }

    #[test]
    fn size_cap_drops_oldest_compressed_days() {
        let dir = std::env::temp_dir().join(format!("pb-hist-cap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut s = Store::open(&dir.join("h.db")).unwrap();
        // Noisy data compresses poorly: 10 points, 10 days, a sample every 5 s.
        let end = T0 + 10 * DAY;
        let mut seed = 7u64;
        for p in 0..10 {
            let rows: Vec<(String, i64, f64)> = (0..10 * DAY / 5000)
                .map(|i| {
                    seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
                    (format!("p{p}"), T0 + i * 5000, (seed >> 11) as f64)
                })
                .collect();
            for c in rows.chunks(20_000) {
                s.insert(c).unwrap();
            }
        }
        let mut c = cfg();
        for _ in 0..12 {
            s.maintain(end, &c).unwrap();
        }
        let before = count(&s, "SELECT count(DISTINCT hour) FROM blocks");
        assert_eq!(before, 8 * 24);
        c.max_mb = (s.used_bytes() / 1024 / 1024) as u32 / 2;
        s.maintain(end, &c).unwrap();
        assert!(s.used_bytes() <= c.max_mb as u64 * 1024 * 1024 + 4 * 1024 * 1024, "{} vs cap {} MB", s.used_bytes(), c.max_mb);
        let after = count(&s, "SELECT count(DISTINCT hour) FROM blocks");
        assert!(after < before);
        let oldest: i64 = count(&s, "SELECT min(hour) FROM blocks");
        assert!(oldest > T0, "the oldest days went first");
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downsample_keeps_extremes_in_order() {
        let mut v: Vec<(i64, f64)> = (0..1000).map(|i| (i, 10.0)).collect();
        v[500].1 = 99.0;
        v[501].1 = -5.0;
        let d = downsample(&v, 40);
        assert!(d.len() <= 42);
        assert!(d.iter().any(|s| s.1 == 99.0) && d.iter().any(|s| s.1 == -5.0));
        assert!(d.windows(2).all(|w| w[0].0 <= w[1].0));
    }
}
