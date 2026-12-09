//! Multi-member aggregators → host points `agg_N`.
//! Quality is worst-wins across contributing members.

use crate::calc::fmt_num;
use pb_points::{PointValue, Quality};
use std::collections::{HashMap, VecDeque};

/// One aggregator step synced from the hub diagram.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct AggConfig {
    pub id: u64,
    pub label: String,
    pub mode: String,
    /// `none` | `n:<count>` | `t:<secs>` (sliding) | `b:<secs>` (fixed, clock-aligned)
    pub window: String,
    pub members: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
struct AggSample {
    t_ms: u64,
    v: f64,
    q: Quality,
}

/// Most samples a fixed window keeps for `median` (other modes use running totals).
const MEDIAN_CAP: usize = 50_000;

/// Running totals for one fixed (clock-aligned) window.
#[derive(Debug, Clone, Default)]
struct Acc {
    n: usize,
    sum: f64,
    min: f64,
    max: f64,
    first: f64,
    last: f64,
    q: Option<Quality>,
    /// Only filled for `median`, capped at [`MEDIAN_CAP`].
    vals: Vec<f64>,
}

impl Acc {
    fn add(&mut self, v: f64, q: Quality, keep: bool) {
        if self.n == 0 {
            self.min = v;
            self.max = v;
            self.first = v;
        } else {
            self.min = self.min.min(v);
            self.max = self.max.max(v);
        }
        self.n += 1;
        self.sum += v;
        self.last = v;
        self.q = Some(self.q.map_or(q, |cur| worse(cur, q)));
        if keep && self.vals.len() < MEDIAN_CAP {
            self.vals.push(v);
        }
    }

    fn result(&self, mode: &str) -> Option<(f64, Quality)> {
        let q = self.q?;
        if self.n == 0 {
            return None;
        }
        let v = match mode {
            "sum" => self.sum,
            "count" => self.n as f64,
            "min" => self.min,
            "max" => self.max,
            "first" => self.first,
            "last" => self.last,
            "range" => self.max - self.min,
            "delta" => self.last - self.first,
            "median" => median(self.vals.clone())?,
            _ => self.sum / self.n as f64,
        };
        Some((v, q))
    }
}

/// State of one fixed-window aggregator: the window being filled and the last result.
#[derive(Debug, Clone, Default)]
struct Bucket {
    /// Window spec + mode this state was built for; a change starts over.
    key: String,
    /// Start of the current window, in local-time ms.
    start: i64,
    acc: Acc,
    /// Result of the last finished window, held until the next one ends.
    held: Option<(f64, Quality)>,
}

/// Per-aggregator history for windowed modes.
#[derive(Debug, Default)]
pub struct AggRuntime {
    /// Samples per aggregator id (flattened member reads over time).
    hist: HashMap<u64, VecDeque<AggSample>>,
    /// Fixed-window state per aggregator id.
    buckets: HashMap<u64, Bucket>,
    /// Last member stamp sampled, per aggregator id → member name. Windows only take a
    /// sample when a member actually updated, so they follow the source rate, not the tick.
    seen: HashMap<u64, HashMap<String, u64>>,
}

impl AggRuntime {
    pub fn clear(&mut self) {
        self.hist.clear();
        self.buckets.clear();
        self.seen.clear();
    }
}

/// Fixed window length in ms for a `b:<secs>` spec.
pub fn fixed_window_ms(spec: &str) -> Option<u64> {
    let rest = spec.trim().strip_prefix("b:")?;
    let secs = rest.trim().parse::<f64>().ok().filter(|s| *s > 0.0)?;
    Some((secs * 1000.0).round().max(1.0) as u64)
}

/// Modes that look at the current member values only, never at history.
fn current_only_mode(mode: &str) -> bool {
    matches!(mode, "any-good" | "majority")
}

/// Fewest members an aggregator needs: windowed modes run on one point
/// (its history is the data); current-value combines need two.
pub fn min_members(mode: &str, window: &str) -> usize {
    let windowed = fixed_window_ms(window).is_some() || parse_window(window) != (None, None);
    if windowed && !current_only_mode(mode) {
        1
    } else {
        2
    }
}

/// Local-time offset from UTC in ms at instant `t_ms`.
fn local_offset_ms(t_ms: u64) -> i64 {
    use chrono::{Local, Offset, TimeZone};
    Local
        .timestamp_millis_opt(t_ms as i64)
        .single()
        .map(|d| d.offset().fix().local_minus_utc() as i64 * 1000)
        .unwrap_or(0)
}

/// Start (local-time ms) of the clock-aligned window holding `t_ms`.
fn bucket_start(t_ms: u64, len_ms: u64, offset_ms: i64) -> i64 {
    let local = t_ms as i64 + offset_ms;
    local - local.rem_euclid(len_ms as i64)
}

/// When (UTC ms) the fixed window holding `t_ms` ends, aligned to local time.
pub fn next_fixed_boundary_ms(t_ms: u64, len_ms: u64) -> u64 {
    let off = local_offset_ms(t_ms);
    (bucket_start(t_ms, len_ms, off) + len_ms as i64 - off).max(0) as u64
}

/// Parse window spec → (max_count, max_age_ms). Both None = current values only.
pub fn parse_window(spec: &str) -> (Option<usize>, Option<u64>) {
    let t = spec.trim();
    if t.is_empty() || t.eq_ignore_ascii_case("none") {
        return (None, None);
    }
    if let Some(rest) = t.strip_prefix("n:") {
        let n = rest.trim().parse::<usize>().ok().filter(|n| *n > 0);
        return (n, None);
    }
    if let Some(rest) = t.strip_prefix("t:") {
        let secs = rest.trim().parse::<f64>().ok().filter(|s| *s > 0.0);
        return (None, secs.map(|s| (s * 1000.0).round() as u64));
    }
    // Bare number → treat as last N.
    if let Ok(n) = t.parse::<usize>() {
        if n > 0 {
            return (Some(n), None);
        }
    }
    (None, None)
}

fn worse(a: Quality, b: Quality) -> Quality {
    use Quality::*;
    match (a, b) {
        (Bad, _) | (_, Bad) => Bad,
        (Uncertain, _) | (_, Uncertain) => Uncertain,
        _ => Good,
    }
}

fn parse_num(v: &PointValue) -> Option<f64> {
    match v {
        PointValue::F64(x) => Some(*x),
        PointValue::I64(x) => Some(*x as f64),
        PointValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        PointValue::String(s) => {
            let t = s.trim();
            match t.to_ascii_lowercase().as_str() {
                "true" | "on" => Some(1.0),
                "false" | "off" => Some(0.0),
                _ => t.parse().ok(),
            }
        }
        PointValue::Bytes(_) => None,
    }
}

fn truthy(v: f64) -> bool {
    v.abs() > 1e-12
}

fn median(mut xs: Vec<f64>) -> Option<f64> {
    if xs.is_empty() {
        return None;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = xs.len();
    if n % 2 == 1 {
        Some(xs[n / 2])
    } else {
        Some((xs[n / 2 - 1] + xs[n / 2]) * 0.5)
    }
}

/// Output short id for an aggregator step.
pub fn agg_point_name(id: u64) -> String {
    format!("agg_{id}")
}

/// One member reading from the host store.
#[derive(Debug, Clone)]
pub struct MemberReading {
    pub name: String,
    pub value: PointValue,
    pub quality: Quality,
    pub updated_ms: u64,
}

/// Result of evaluating one aggregator.
#[derive(Debug, Clone)]
pub struct AggOutput {
    pub name: String,
    pub value: String,
    pub quality: Quality,
}

fn combine(mode: &str, samples: &[AggSample], current: &[MemberReading]) -> Option<(f64, Quality)> {
    let mut q = Quality::Good;
    for s in samples {
        q = worse(q, s.q);
    }
    if samples.is_empty() && current.is_empty() {
        return None;
    }
    // Digital modes prefer current member set.
    match mode {
        "any-good" => {
            let mut q = Quality::Good;
            let mut any = false;
            for m in current {
                q = worse(q, m.quality);
                if m.quality == Quality::Good {
                    any = true;
                }
            }
            if current.is_empty() {
                return None;
            }
            Some((if any { 1.0 } else { 0.0 }, q))
        }
        "majority" => {
            let mut q = Quality::Good;
            let mut yes = 0usize;
            let mut n = 0usize;
            for m in current {
                q = worse(q, m.quality);
                n += 1;
                if parse_num(&m.value).map(truthy).unwrap_or(false) {
                    yes += 1;
                }
            }
            if n == 0 {
                return None;
            }
            Some((if yes * 2 > n { 1.0 } else { 0.0 }, q))
        }
        "count" => Some((samples.len() as f64, q)),
        "first" => samples.first().map(|s| (s.v, worse(q, s.q))),
        "last" => samples.last().map(|s| (s.v, worse(q, s.q))),
        "sum" => {
            if samples.is_empty() {
                return None;
            }
            Some((samples.iter().map(|s| s.v).sum(), q))
        }
        "mean" => {
            if samples.is_empty() {
                return None;
            }
            let sum: f64 = samples.iter().map(|s| s.v).sum();
            Some((sum / samples.len() as f64, q))
        }
        "min" => samples
            .iter()
            .map(|s| s.v)
            .reduce(f64::min)
            .map(|v| (v, q)),
        "max" => samples
            .iter()
            .map(|s| s.v)
            .reduce(f64::max)
            .map(|v| (v, q)),
        "median" => median(samples.iter().map(|s| s.v).collect()).map(|v| (v, q)),
        "range" => {
            let lo = samples.iter().map(|s| s.v).reduce(f64::min)?;
            let hi = samples.iter().map(|s| s.v).reduce(f64::max)?;
            Some((hi - lo, q))
        }
        "delta" => {
            let a = samples.first()?;
            let b = samples.last()?;
            Some((b.v - a.v, q))
        }
        _ => {
            // Default mean.
            if samples.is_empty() {
                return None;
            }
            let sum: f64 = samples.iter().map(|s| s.v).sum();
            Some((sum / samples.len() as f64, q))
        }
    }
}

fn push_window(
    hist: &mut VecDeque<AggSample>,
    readings: &[MemberReading],
    at_ms: u64,
    max_n: Option<usize>,
    max_age: Option<u64>,
) {
    for m in readings {
        let Some(v) = parse_num(&m.value) else {
            continue;
        };
        hist.push_back(AggSample {
            t_ms: at_ms.max(m.updated_ms),
            v,
            q: m.quality,
        });
    }
    if let Some(age) = max_age {
        let cutoff = at_ms.saturating_sub(age);
        while hist.front().is_some_and(|s| s.t_ms < cutoff) {
            hist.pop_front();
        }
    }
    if let Some(n) = max_n {
        while hist.len() > n {
            hist.pop_front();
        }
    }
}

/// Evaluate all aggregators that have enough members; update window history.
pub fn evaluate_all(
    configs: &[AggConfig],
    rt: &mut AggRuntime,
    lookup: &dyn Fn(&str) -> Option<MemberReading>,
) -> Vec<AggOutput> {
    let t = pb_points::now_ms();
    evaluate_all_at(configs, rt, lookup, t, local_offset_ms(t))
}

/// Feed one tick into a fixed window; returns the held result of the last finished window.
fn step_fixed(
    b: &mut Bucket,
    cfg: &AggConfig,
    readings: &[MemberReading],
    fresh: &[MemberReading],
    t: u64,
    len_ms: u64,
    offset_ms: i64,
) -> Option<(f64, Quality)> {
    let key = format!("{}|{}", cfg.window.trim(), cfg.mode);
    let start = bucket_start(t, len_ms, offset_ms);
    if b.key != key {
        *b = Bucket { key, start, ..Default::default() };
    } else if start != b.start {
        // Window ended: publish it (a partial first window too) and start the next.
        let res = if current_only_mode(&cfg.mode) {
            combine(&cfg.mode, &[], readings)
        } else {
            b.acc.result(&cfg.mode)
        };
        if res.is_some() {
            b.held = res;
        }
        b.acc = Acc::default();
        b.start = start;
    }
    let keep = cfg.mode == "median";
    for m in fresh {
        if let Some(v) = parse_num(&m.value) {
            b.acc.add(v, m.quality, keep);
        }
    }
    b.held
}

fn evaluate_all_at(
    configs: &[AggConfig],
    rt: &mut AggRuntime,
    lookup: &dyn Fn(&str) -> Option<MemberReading>,
    t: u64,
    offset_ms: i64,
) -> Vec<AggOutput> {
    let mut out = Vec::new();
    for cfg in configs {
        let members: Vec<String> = cfg
            .members
            .iter()
            .map(|m| m.trim().to_string())
            .filter(|m| !m.is_empty())
            .collect();
        let need = min_members(&cfg.mode, &cfg.window);
        if members.len() < need {
            continue;
        }
        let readings: Vec<MemberReading> = members
            .iter()
            .filter_map(|name| lookup(name))
            .collect();
        if readings.len() < need {
            continue;
        }
        // Members that updated since the last tick (all of them the first time).
        let seen = rt.seen.entry(cfg.id).or_default();
        seen.retain(|k, _| members.contains(k));
        let fresh: Vec<MemberReading> = readings
            .iter()
            .filter(|m| seen.get(&m.name) != Some(&m.updated_ms))
            .cloned()
            .collect();
        for m in &fresh {
            seen.insert(m.name.clone(), m.updated_ms);
        }
        if let Some(len_ms) = fixed_window_ms(&cfg.window) {
            rt.hist.remove(&cfg.id);
            let b = rt.buckets.entry(cfg.id).or_default();
            if let Some((v, q)) = step_fixed(b, cfg, &readings, &fresh, t, len_ms, offset_ms) {
                out.push(AggOutput { name: agg_point_name(cfg.id), value: fmt_num(v), quality: q });
            }
            continue;
        }
        rt.buckets.remove(&cfg.id);
        let (max_n, max_age) = parse_window(&cfg.window);
        let hist = rt.hist.entry(cfg.id).or_default();
        if max_n.is_none() && max_age.is_none() {
            // none → current snapshot only (replace hist each tick).
            hist.clear();
            for m in &readings {
                if let Some(v) = parse_num(&m.value) {
                    hist.push_back(AggSample {
                        t_ms: t.max(m.updated_ms),
                        v,
                        q: m.quality,
                    });
                }
            }
        } else {
            // Sliding: one sample per member update, and a new result only then —
            // a single-channel window runs at that channel's rate.
            if fresh.is_empty() {
                continue;
            }
            push_window(hist, &fresh, t, max_n, max_age);
        }
        let samples: Vec<AggSample> = hist.iter().copied().collect();
        if let Some((v, q)) = combine(&cfg.mode, &samples, &readings) {
            out.push(AggOutput {
                name: agg_point_name(cfg.id),
                value: fmt_num(v),
                quality: q,
            });
        }
    }
    out
}

/// Peek without mutating history (uses a throwaway runtime clone of hist… or current-only).
pub fn peek_one(
    cfg: &AggConfig,
    rt: &AggRuntime,
    lookup: &dyn Fn(&str) -> Option<MemberReading>,
) -> Option<AggOutput> {
    let members: Vec<String> = cfg
        .members
        .iter()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty())
        .collect();
    let need = min_members(&cfg.mode, &cfg.window);
    if members.len() < need {
        return None;
    }
    if fixed_window_ms(&cfg.window).is_some() {
        let key = format!("{}|{}", cfg.window.trim(), cfg.mode);
        let (v, q) = rt.buckets.get(&cfg.id).filter(|b| b.key == key)?.held?;
        return Some(AggOutput { name: agg_point_name(cfg.id), value: fmt_num(v), quality: q });
    }
    let readings: Vec<MemberReading> = members
        .iter()
        .filter_map(|name| lookup(name))
        .collect();
    if readings.len() < need {
        return None;
    }
    let (max_n, max_age) = parse_window(&cfg.window);
    let samples: Vec<AggSample> = if max_n.is_none() && max_age.is_none() {
        readings
            .iter()
            .filter_map(|m| {
                parse_num(&m.value).map(|v| AggSample {
                    t_ms: m.updated_ms,
                    v,
                    q: m.quality,
                })
            })
            .collect()
    } else {
        rt.hist
            .get(&cfg.id)
            .map(|h| h.iter().copied().collect())
            .unwrap_or_default()
    };
    // No history inside the window yet (steady value, freshly added member,
    // or a remote engine): the current readings are what's held, so use them.
    let samples = if samples.is_empty() {
        readings
            .iter()
            .filter_map(|m| parse_num(&m.value).map(|v| AggSample { t_ms: m.updated_ms, v, q: m.quality }))
            .collect()
    } else {
        samples
    };
    let (v, q) = combine(&cfg.mode, &samples, &readings)?;
    Some(AggOutput {
        name: agg_point_name(cfg.id),
        value: fmt_num(v),
        quality: q,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every read is a fresh update (new stamp), like a source that changes each tick.
    fn reading(name: &str, v: f64, q: Quality) -> MemberReading {
        use std::sync::atomic::{AtomicU64, Ordering};
        static STAMP: AtomicU64 = AtomicU64::new(1);
        MemberReading {
            name: name.into(),
            value: PointValue::F64(v),
            quality: q,
            updated_ms: STAMP.fetch_add(1, Ordering::Relaxed),
        }
    }

    #[test]
    fn sliding_window_follows_member_rate() {
        use std::cell::Cell;
        // One member updating every 2 s; engine ticks every 100 ms.
        let val = Cell::new(0.0);
        let stamp = Cell::new(0u64);
        let map = |n: &str| {
            Some(MemberReading {
                name: n.into(),
                value: PointValue::F64(val.get()),
                quality: Quality::Good,
                updated_ms: stamp.get(),
            })
        };
        let cfgs = [cfg(11, "mean", "t:15", &["a"])];
        let mut rt = AggRuntime::default();
        let base = 1_800_000_000_000u64;
        let mut results = Vec::new();
        for tick in 0..60u64 {
            let t = base + tick * 100;
            if tick % 20 == 0 {
                val.set((tick / 20 + 1) as f64 * 10.0);
                stamp.set(t);
            }
            for o in evaluate_all_at(&cfgs, &mut rt, &map, t, 0) {
                results.push((tick, o.value));
            }
        }
        // Three member updates → three results, each the mean of real samples only.
        assert_eq!(
            results,
            vec![(0, "10".into()), (20, "15".into()), (40, "20".into())]
        );
    }

    #[test]
    fn mean_of_two_members() {
        let cfg = AggConfig {
            id: 7,
            mode: "mean".into(),
            window: "none".into(),
            members: vec!["a".into(), "b".into()],
            ..Default::default()
        };
        let mut rt = AggRuntime::default();
        let map = |n: &str| match n {
            "a" => Some(reading("a", 10.0, Quality::Good)),
            "b" => Some(reading("b", 30.0, Quality::Good)),
            _ => None,
        };
        let out = evaluate_all(&[cfg], &mut rt, &map);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "agg_7");
        assert_eq!(out[0].value, "20");
        assert_eq!(out[0].quality, Quality::Good);
    }

    #[test]
    fn quality_worst_wins() {
        let cfg = AggConfig {
            id: 1,
            mode: "sum".into(),
            window: "none".into(),
            members: vec!["a".into(), "b".into()],
            ..Default::default()
        };
        let mut rt = AggRuntime::default();
        let map = |n: &str| match n {
            "a" => Some(reading("a", 1.0, Quality::Good)),
            "b" => Some(reading("b", 2.0, Quality::Bad)),
            _ => None,
        };
        let out = evaluate_all(&[cfg], &mut rt, &map);
        assert_eq!(out[0].quality, Quality::Bad);
        assert_eq!(out[0].value, "3");
    }

    #[test]
    fn needs_two_members() {
        let cfg = AggConfig {
            id: 2,
            mode: "mean".into(),
            window: "none".into(),
            members: vec!["a".into()],
            ..Default::default()
        };
        let mut rt = AggRuntime::default();
        let map = |n: &str| Some(reading(n, 1.0, Quality::Good));
        assert!(evaluate_all(&[cfg], &mut rt, &map).is_empty());
    }

    fn cfg(id: u64, mode: &str, window: &str, members: &[&str]) -> AggConfig {
        AggConfig {
            id,
            mode: mode.into(),
            window: window.into(),
            members: members.iter().map(|m| m.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn single_member_needs_a_window() {
        let one = |n: &str| Some(reading(n, 4.0, Quality::Good));
        let mut rt = AggRuntime::default();
        assert!(evaluate_all(&[cfg(1, "max", "none", &["a"])], &mut rt, &one).is_empty());
        assert!(evaluate_all(&[cfg(2, "majority", "t:60", &["a"])], &mut rt, &one).is_empty());
        let out = evaluate_all(&[cfg(3, "max", "t:60", &["a"])], &mut rt, &one);
        assert_eq!(out[0].value, "4");
        assert_eq!(min_members("max", "b:60"), 1);
        assert_eq!(min_members("mean", "n:5"), 1);
        assert_eq!(min_members("mean", "none"), 2);
    }

    #[test]
    fn fixed_window_aligns_to_clock_and_holds() {
        use std::cell::Cell;
        let val = Cell::new(0.0);
        let map = |n: &str| Some(reading(n, val.get(), Quality::Good));
        let cfgs = [cfg(5, "max", "b:60", &["a"]), cfg(6, "min", "b:60", &["a"])];
        let mut rt = AggRuntime::default();
        let base = 1_800_000_000_000u64; // a whole minute
        // Partial first window starts mid-minute: nothing yet.
        val.set(3.0);
        assert!(evaluate_all_at(&cfgs, &mut rt, &map, base + 30_000, 0).is_empty());
        val.set(9.0);
        assert!(evaluate_all_at(&cfgs, &mut rt, &map, base + 59_999, 0).is_empty());
        // Minute ends: the partial window is reported.
        val.set(1.0);
        let out = evaluate_all_at(&cfgs, &mut rt, &map, base + 60_000, 0);
        assert_eq!((out[0].value.as_str(), out[1].value.as_str()), ("9", "3"));
        // Held through the next minute even as values change.
        val.set(100.0);
        let out = evaluate_all_at(&cfgs, &mut rt, &map, base + 90_000, 0);
        assert_eq!((out[0].value.as_str(), out[1].value.as_str()), ("9", "3"));
        let peek = peek_one(&cfgs[0], &rt, &map).unwrap();
        assert_eq!(peek.value, "9");
        val.set(50.0);
        let out = evaluate_all_at(&cfgs, &mut rt, &map, base + 120_000, 0);
        assert_eq!((out[0].value.as_str(), out[1].value.as_str()), ("100", "1"));
    }

    #[test]
    fn fixed_window_uses_local_offset() {
        // 5-minute windows with a +1 h 30 min offset still start on :00/:05 local.
        let len = 300_000;
        let off = 5_400_000;
        let t = 1_800_000_000_000u64 + 123_456;
        let start = bucket_start(t, len, off);
        assert_eq!(start.rem_euclid(len as i64), 0);
        assert!(start <= t as i64 + off && t as i64 + off < start + len as i64);
        // Hourly with a +5:30 offset aligns to the local hour, not the UTC one.
        let h = 3_600_000;
        assert_eq!(bucket_start(t, h, 19_800_000).rem_euclid(h as i64), 0);
        assert_ne!(
            bucket_start(t, h, 19_800_000) - 19_800_000,
            bucket_start(t, h, 0)
        );
    }

    #[test]
    fn range_and_delta() {
        use std::cell::Cell;
        let val = Cell::new(0.0);
        let map = |n: &str| Some(reading(n, val.get(), Quality::Good));
        let cfgs = [cfg(7, "range", "b:60", &["a"]), cfg(8, "delta", "b:60", &["a"])];
        let mut rt = AggRuntime::default();
        let base = 1_800_000_000_000u64;
        for (dt, v) in [(0, 10.0), (10_000, 4.0), (20_000, 12.0), (30_000, 7.0)] {
            val.set(v);
            evaluate_all_at(&cfgs, &mut rt, &map, base + dt, 0);
        }
        let out = evaluate_all_at(&cfgs, &mut rt, &map, base + 60_000, 0);
        assert_eq!((out[0].value.as_str(), out[1].value.as_str()), ("8", "-3"));
        // Sliding windows support them too.
        let mut rt = AggRuntime::default();
        let two = |n: &str| match n {
            "a" => Some(reading("a", 2.0, Quality::Good)),
            _ => Some(reading("b", 9.0, Quality::Good)),
        };
        let out = evaluate_all(&[cfg(9, "range", "none", &["a", "b"])], &mut rt, &two);
        assert_eq!(out[0].value, "7");
    }

    #[test]
    fn hysteresis_majority() {
        let cfg = AggConfig {
            id: 3,
            mode: "majority".into(),
            window: "none".into(),
            members: vec!["a".into(), "b".into(), "c".into()],
            ..Default::default()
        };
        let mut rt = AggRuntime::default();
        let map = |n: &str| match n {
            "a" => Some(reading("a", 1.0, Quality::Good)),
            "b" => Some(reading("b", 1.0, Quality::Good)),
            "c" => Some(reading("c", 0.0, Quality::Good)),
            _ => None,
        };
        let out = evaluate_all(&[cfg], &mut rt, &map);
        assert_eq!(out[0].value, "1");
    }
}
