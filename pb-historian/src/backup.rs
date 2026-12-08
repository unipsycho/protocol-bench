//! Month-by-month backup of logged data to CSV, Parquet and / or a standalone SQLite file.
//!
//! A month is exported from its own read connection inside one read transaction, so the
//! writer keeps logging (and compacting) while a backup runs and the export still sees one
//! consistent snapshot. Files are written as `<name>.tmp` and renamed when complete.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Utc};
use parquet::basic::Compression;
use parquet::data_type::{ByteArray, ByteArrayType, DoubleType, Int64Type};
use parquet::file::properties::WriterProperties;
use parquet::file::writer::SerializedFileWriter;
use parquet::schema::parser::parse_message_type;
use rusqlite::{params, Connection};

use crate::store::Store;
use crate::BackupFormat;

/// `YYYY-MM` of a time (UTC).
pub fn month_label(ms: i64) -> String {
    let d = DateTime::from_timestamp_millis(ms).unwrap_or_default();
    format!("{:04}-{:02}", d.year(), d.month())
}

/// The month before the one containing `now` (UTC).
pub fn previous_month(now_ms: i64) -> String {
    let d = DateTime::from_timestamp_millis(now_ms).unwrap_or_default();
    let (y, m) = if d.month() == 1 { (d.year() - 1, 12) } else { (d.year(), d.month() - 1) };
    format!("{y:04}-{m:02}")
}

/// `[start, end)` in ms of a `YYYY-MM` month (UTC).
pub fn month_bounds(label: &str) -> Option<(i64, i64)> {
    let (y, m) = label.split_once('-')?;
    let (y, m): (i32, u32) = (y.parse().ok()?, m.parse().ok()?);
    let start = NaiveDate::from_ymd_opt(y, m, 1)?;
    let next = if m == 12 { NaiveDate::from_ymd_opt(y + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(y, m + 1, 1)? };
    let ms = |d: NaiveDate| Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).timestamp_millis();
    Some((ms(start), ms(next)))
}

fn iso(ms: i64) -> String {
    DateTime::from_timestamp_millis(ms).map(|d| d.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()).unwrap_or_default()
}

/// One output file being written.
enum Sink {
    Csv(BufWriter<File>),
    Parquet(SerializedFileWriter<File>),
    Sqlite(Connection),
}

const PARQUET_SCHEMA: &str = "message protocol_bench_log {
    REQUIRED INT64 time (TIMESTAMP(MILLIS, true));
    REQUIRED BYTE_ARRAY point (UTF8);
    REQUIRED BYTE_ARRAY label (UTF8);
    REQUIRED DOUBLE value;
}";

fn pe(err: parquet::errors::ParquetError) -> String {
    err.to_string()
}

impl Sink {
    fn open(fmt: BackupFormat, tmp: &Path) -> Result<Sink, String> {
        let _ = std::fs::remove_file(tmp);
        Ok(match fmt {
            BackupFormat::Csv => {
                let mut w = BufWriter::new(File::create(tmp).map_err(|e| e.to_string())?);
                writeln!(w, "time_utc,epoch_ms,point,label,value").map_err(|e| e.to_string())?;
                Sink::Csv(w)
            }
            BackupFormat::Parquet => {
                let schema = Arc::new(parse_message_type(PARQUET_SCHEMA).map_err(pe)?);
                let props = Arc::new(WriterProperties::builder().set_compression(Compression::SNAPPY).build());
                Sink::Parquet(SerializedFileWriter::new(File::create(tmp).map_err(|e| e.to_string())?, schema, props).map_err(pe)?)
            }
            BackupFormat::Sqlite => {
                let c = Connection::open(tmp).map_err(|e| e.to_string())?;
                c.execute_batch(
                    "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
                     CREATE TABLE samples(point TEXT NOT NULL, ts INTEGER NOT NULL, v REAL NOT NULL);
                     CREATE TABLE labels(point TEXT PRIMARY KEY, label TEXT NOT NULL);
                     CREATE VIEW samples_utc AS SELECT s.point, COALESCE(l.label, '') AS label, strftime('%Y-%m-%dT%H:%M:%fZ', s.ts / 1000.0, 'unixepoch') AS time_utc, s.v
                         FROM samples s LEFT JOIN labels l ON l.point = s.point;
                     BEGIN;",
                )
                .map_err(|e| e.to_string())?;
                Sink::Sqlite(c)
            }
        })
    }

    /// One point's samples for the month.
    fn write(&mut self, point: &str, label: &str, rows: &[(i64, f64)]) -> Result<(), String> {
        match self {
            Sink::Csv(w) => {
                let name = csv_field(point);
                let label = csv_field(label);
                for (t, v) in rows {
                    writeln!(w, "{},{t},{name},{label},{v}", iso(*t)).map_err(|e| e.to_string())?;
                }
            }
            Sink::Parquet(w) => {
                // One row group per point: the point column is one repeated value, which
                // Parquet's dictionary encoding stores almost for free.
                let times: Vec<i64> = rows.iter().map(|r| r.0).collect();
                let names: Vec<ByteArray> = rows.iter().map(|_| ByteArray::from(point)).collect();
                let labels: Vec<ByteArray> = rows.iter().map(|_| ByteArray::from(label)).collect();
                let values: Vec<f64> = rows.iter().map(|r| r.1).collect();
                let mut rg = w.next_row_group().map_err(pe)?;
                let mut i = 0;
                while let Some(mut col) = rg.next_column().map_err(pe)? {
                    match i {
                        0 => col.typed::<Int64Type>().write_batch(&times, None, None).map(|_| ()).map_err(pe)?,
                        1 => col.typed::<ByteArrayType>().write_batch(&names, None, None).map(|_| ()).map_err(pe)?,
                        2 => col.typed::<ByteArrayType>().write_batch(&labels, None, None).map(|_| ()).map_err(pe)?,
                        _ => col.typed::<DoubleType>().write_batch(&values, None, None).map(|_| ()).map_err(pe)?,
                    }
                    col.close().map_err(pe)?;
                    i += 1;
                }
                rg.close().map_err(pe)?;
            }
            Sink::Sqlite(c) => {
                if !label.is_empty() {
                    c.execute("INSERT OR REPLACE INTO labels(point, label) VALUES (?1, ?2)", params![point, label]).map_err(|e| e.to_string())?;
                }
                let mut st = c.prepare_cached("INSERT INTO samples(point, ts, v) VALUES (?1, ?2, ?3)").map_err(|e| e.to_string())?;
                for (t, v) in rows {
                    st.execute(params![point, t, v]).map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> Result<(), String> {
        match self {
            Sink::Csv(mut w) => w.flush().map_err(|e| e.to_string()),
            Sink::Parquet(w) => w.close().map(|_| ()).map_err(pe),
            Sink::Sqlite(c) => c.execute_batch("COMMIT; CREATE INDEX samples_point_ts ON samples(point, ts);").map_err(|e| e.to_string()),
        }
    }
}

/// Export one month of `db` into `dir` as `<stem>-<YYYY-MM>.<ext>` per format. Returns the files
/// written and the number of samples per file. A month with no data writes nothing.
/// Quote a CSV field when it holds a comma, quote or newline.
pub(crate) fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n']) { format!("\"{}\"", s.replace('"', "\"\"")) } else { s.to_string() }
}

pub fn export_month(
    db: &Path,
    month: &str,
    formats: &[BackupFormat],
    dir: &Path,
    stem: &str,
    labels: &std::collections::HashMap<String, String>,
) -> Result<(Vec<PathBuf>, u64), String> {
    let (from, to) = month_bounds(month).ok_or_else(|| format!("bad month {month}"))?;
    if formats.is_empty() {
        return Ok((Vec::new(), 0));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let store = Store::open(db)?;
    store.conn().execute_batch("BEGIN").map_err(|e| e.to_string())?;
    let result = (|| {
        let tags = store.all_tags();
        let mut sinks: Vec<(BackupFormat, PathBuf, Sink)> = Vec::new();
        let mut total = 0u64;
        for (tag, name) in tags {
            let rows = store.samples_tag(tag, from, to, usize::MAX)?;
            if rows.is_empty() {
                continue;
            }
            if sinks.is_empty() {
                for &f in formats {
                    let tmp = dir.join(format!("{stem}-{month}.{}.tmp", f.ext()));
                    sinks.push((f, tmp.clone(), Sink::open(f, &tmp)?));
                }
            }
            for (_, _, s) in sinks.iter_mut() {
                s.write(&name, labels.get(&name).map(String::as_str).unwrap_or(""), &rows)?;
            }
            total += rows.len() as u64;
        }
        let mut out = Vec::new();
        for (f, tmp, s) in sinks {
            s.finish()?;
            let dest = dir.join(format!("{stem}-{month}.{}", f.ext()));
            std::fs::rename(&tmp, &dest).map_err(|e| format!("{}: {e}", dest.display()))?;
            out.push(dest);
        }
        Ok((out, total))
    })();
    let _ = store.conn().execute_batch("COMMIT");
    if result.is_err() {
        for f in formats {
            let _ = std::fs::remove_file(dir.join(format!("{stem}-{month}.{}.tmp", f.ext())));
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use parquet::file::reader::{FileReader, SerializedFileReader};

    #[test]
    fn month_math() {
        let (a, b) = month_bounds("2026-12").unwrap();
        assert_eq!(month_label(a), "2026-12");
        assert_eq!(month_label(b), "2027-01");
        assert_eq!(month_label(b - 1), "2026-12");
        assert_eq!(previous_month(a), "2026-11");
        assert_eq!(previous_month(month_bounds("2027-01").unwrap().0 + 5), "2026-12");
        assert!(month_bounds("2026-13").is_none() && month_bounds("junk").is_none());
    }

    #[test]
    fn exports_a_month_in_every_format() {
        let dir = std::env::temp_dir().join(format!("pb-hist-backup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let db = dir.join("h.db");
        let (from, to) = month_bounds("2026-11").unwrap();
        {
            let mut s = Store::open(&db).unwrap();
            // Inside the month, plus one sample on each side that must not be exported.
            let mut rows: Vec<(String, i64, f64)> = (0..1000).map(|i| ("tank,level".to_string(), from + i * 60_000, i as f64)).collect();
            rows.extend((0..500).map(|i| ("pump".to_string(), from + i * 1000, 1.5)));
            rows.push(("pump".into(), from - 1, 9.0));
            rows.push(("pump".into(), to, 9.0));
            s.insert(&rows).unwrap();
            // Compress part of it: exports read blocks and raw alike.
            s.maintain(to + 10 * crate::store::DAY, &crate::LoggingConfig::default()).unwrap();
        }
        let out = dir.join("out");
        let labels = std::collections::HashMap::from([("pump".to_string(), "Pump 1".to_string())]);
        let (files, n) = export_month(&db, "2026-11", &BackupFormat::ALL, &out, "Plant", &labels).unwrap();
        assert_eq!(n, 1500);
        assert_eq!(files.len(), 3);
        assert!(files.iter().all(|f| f.is_file()));
        assert!(std::fs::read_dir(&out).unwrap().flatten().all(|e| !e.file_name().to_string_lossy().ends_with(".tmp")));

        let csv = std::fs::read_to_string(out.join("Plant-2026-11.csv")).unwrap();
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 1501);
        assert_eq!(lines[0], "time_utc,epoch_ms,point,label,value");
        assert!(lines.contains(&format!("2026-11-01T00:00:00.000Z,{from},pump,Pump 1,1.5").as_str()));
        assert!(csv.contains("\"tank,level\""), "names with commas are quoted");

        let pq = SerializedFileReader::new(File::open(out.join("Plant-2026-11.parquet")).unwrap()).unwrap();
        assert_eq!(pq.metadata().file_metadata().num_rows(), 1500);
        assert_eq!(pq.metadata().num_row_groups(), 2);

        let c = Connection::open(out.join("Plant-2026-11.db")).unwrap();
        let k: i64 = c.query_row("SELECT count(*) FROM samples WHERE point='pump'", [], |r| r.get(0)).unwrap();
        assert_eq!(k, 500);
        let t: String = c.query_row("SELECT time_utc FROM samples_utc ORDER BY time_utc LIMIT 1", [], |r| r.get(0)).unwrap();
        assert!(t.starts_with("2026-11-01T00:00:00"), "{t}");
        let l: String = c.query_row("SELECT label FROM samples_utc WHERE point='pump' LIMIT 1", [], |r| r.get(0)).unwrap();
        assert_eq!(l, "Pump 1");

        // A month without data writes nothing.
        let (files, n) = export_month(&db, "2025-01", &BackupFormat::ALL, &out, "Plant", &labels).unwrap();
        assert!(files.is_empty() && n == 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
