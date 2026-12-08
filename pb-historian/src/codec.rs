//! Compressed sample blocks (tier 2): Gorilla-style encoding of `(ms, f64)` series.
//!
//! Timestamps are stored as delta-of-deltas in a few variable-width buckets (regular polling
//! makes most of them zero = one bit). Values are XORed with the previous value and only the
//! meaningful middle bits are written (slowly changing values share sign, exponent and high
//! mantissa bits). A typical logged sample costs 1–3 bytes instead of ~30 as a SQLite row.
//!
//! Layout: first timestamp (64 bits), first value (64 bits), then per sample a timestamp code
//! and a value code. The sample count is stored by the caller (the `blocks.n` column).

struct BitWriter {
    buf: Vec<u8>,
    /// Bits used in the last byte (0 = start a new byte).
    used: u8,
}

impl BitWriter {
    fn new() -> Self {
        BitWriter { buf: Vec::new(), used: 0 }
    }

    fn bit(&mut self, b: bool) {
        if self.used == 0 {
            self.buf.push(0);
        }
        if b {
            *self.buf.last_mut().unwrap() |= 0x80 >> self.used;
        }
        self.used = (self.used + 1) % 8;
    }

    /// Low `n` bits of `v`, most significant first.
    fn bits(&mut self, v: u64, n: u32) {
        for i in (0..n).rev() {
            self.bit((v >> i) & 1 == 1);
        }
    }
}

struct BitReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> BitReader<'a> {
    fn bit(&mut self) -> Option<bool> {
        let byte = *self.buf.get(self.pos / 8)?;
        let b = byte & (0x80 >> (self.pos % 8)) != 0;
        self.pos += 1;
        Some(b)
    }

    fn bits(&mut self, n: u32) -> Option<u64> {
        let mut v = 0u64;
        for _ in 0..n {
            v = (v << 1) | self.bit()? as u64;
        }
        Some(v)
    }
}

/// Delta-of-delta buckets: (prefix bits, prefix length, value bits).
const DOD_BUCKETS: [(u64, u32, u32); 3] = [(0b10, 2, 7), (0b110, 3, 9), (0b1110, 4, 12)];

fn put_dod(w: &mut BitWriter, dod: i64) {
    if dod == 0 {
        w.bit(false);
        return;
    }
    for (prefix, plen, vbits) in DOD_BUCKETS {
        let lo = -(1i64 << (vbits - 1)) + 1;
        let hi = 1i64 << (vbits - 1);
        if (lo..=hi).contains(&dod) {
            w.bits(prefix, plen);
            // Shift so the range starts at 0: lo..=hi → 0..2^vbits.
            w.bits((dod - lo) as u64, vbits);
            return;
        }
    }
    w.bits(0b1111, 4);
    w.bits(dod as u64, 64);
}

fn get_dod(r: &mut BitReader) -> Option<i64> {
    if !r.bit()? {
        return Some(0);
    }
    for (_, _, vbits) in DOD_BUCKETS {
        if !r.bit()? {
            let lo = -(1i64 << (vbits - 1)) + 1;
            return Some(r.bits(vbits)? as i64 + lo);
        }
    }
    Some(r.bits(64)? as i64)
}

/// Encode samples (must be in time order). Empty input → empty block.
pub fn encode(samples: &[(i64, f64)]) -> Vec<u8> {
    let Some(&(t0, v0)) = samples.first() else { return Vec::new() };
    let mut w = BitWriter::new();
    w.bits(t0 as u64, 64);
    w.bits(v0.to_bits(), 64);
    let (mut prev_t, mut prev_delta) = (t0, 0i64);
    let mut prev_v = v0.to_bits();
    // Window of meaningful bits of the previous non-zero XOR (leading zeros, length).
    let (mut lead, mut len) = (u32::MAX, 0u32);
    for &(t, v) in &samples[1..] {
        let delta = t - prev_t;
        put_dod(&mut w, delta - prev_delta);
        prev_t = t;
        prev_delta = delta;

        let bits = v.to_bits();
        let x = bits ^ prev_v;
        prev_v = bits;
        if x == 0 {
            w.bit(false);
            continue;
        }
        w.bit(true);
        let l = x.leading_zeros();
        let tz = x.trailing_zeros();
        if lead != u32::MAX && l >= lead && tz >= 64 - lead - len {
            // Fits the previous window: reuse it.
            w.bit(false);
            w.bits(x >> (64 - lead - len), len);
        } else {
            w.bit(true);
            let n = 64 - l - tz;
            w.bits(l as u64, 6);
            w.bits((n - 1) as u64, 6);
            w.bits(x >> tz, n);
            lead = l;
            len = n;
        }
    }
    w.buf
}

/// Decode `n` samples. A corrupt or short block yields what could be read.
pub fn decode(buf: &[u8], n: usize) -> Vec<(i64, f64)> {
    let mut out = Vec::with_capacity(n);
    if n == 0 || buf.is_empty() {
        return out;
    }
    let mut r = BitReader { buf, pos: 0 };
    let (Some(t0), Some(v0)) = (r.bits(64), r.bits(64)) else { return out };
    let (mut t, mut delta) = (t0 as i64, 0i64);
    let mut v = v0;
    out.push((t, f64::from_bits(v)));
    let (mut lead, mut len) = (0u32, 0u32);
    while out.len() < n {
        let Some(dod) = get_dod(&mut r) else { break };
        delta += dod;
        t += delta;
        let Some(changed) = r.bit() else { break };
        if changed {
            let Some(fresh) = r.bit() else { break };
            if fresh {
                let (Some(l), Some(m)) = (r.bits(6), r.bits(6)) else { break };
                lead = l as u32;
                len = m as u32 + 1;
            }
            if len == 0 {
                break;
            }
            let Some(mid) = r.bits(len) else { break };
            v ^= mid << (64 - lead - len);
        }
        out.push((t, f64::from_bits(v)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(s: &[(i64, f64)]) {
        let b = encode(s);
        let d = decode(&b, s.len());
        assert_eq!(d.len(), s.len());
        for (a, b) in s.iter().zip(&d) {
            assert_eq!(a.0, b.0);
            assert_eq!(a.1.to_bits(), b.1.to_bits(), "{a:?} vs {b:?}");
        }
    }

    #[test]
    fn empty_and_single() {
        assert!(encode(&[]).is_empty());
        assert!(decode(&[], 3).is_empty());
        round(&[(1_700_000_000_123, 42.5)]);
    }

    #[test]
    fn regular_polling_compresses_well() {
        let s: Vec<(i64, f64)> = (0..3600).map(|i| (1_700_000_000_000 + i * 1000, 100.0 + (i as f64 / 60.0).sin())).collect();
        round(&s);
        let flat: Vec<(i64, f64)> = (0..3600).map(|i| (1_700_000_000_000 + i * 1000, 7.0)).collect();
        let b = encode(&flat);
        assert!(b.len() <= 3600 * 2 / 8 + 20, "flat signal at a fixed rate is 2 bits a sample: {}", b.len());
        round(&flat);
    }

    #[test]
    fn irregular_times_and_wild_values() {
        let mut seed = 12345u64;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let mut t = 1_600_000_000_000i64;
        let mut s = Vec::new();
        for i in 0..5000 {
            t += match i % 7 {
                0 => (rnd() % 5) as i64,
                1 => (rnd() % 100_000) as i64,
                2 => (rnd() % 10_000_000_000) as i64,
                _ => 1000,
            };
            let v = match i % 5 {
                0 => f64::from_bits(rnd()),
                1 => -0.0,
                2 => f64::NAN,
                3 => (rnd() % 1000) as f64 / 7.0,
                _ => f64::INFINITY,
            };
            s.push((t, v));
        }
        round(&s);
    }

    #[test]
    fn short_block_does_not_panic() {
        let s: Vec<(i64, f64)> = (0..100).map(|i| (i * 1000, i as f64 * 1.5)).collect();
        let b = encode(&s);
        let d = decode(&b[..b.len() / 2], 100);
        assert!(d.len() < 100 && !d.is_empty());
        assert_eq!(&d[..], &s[..d.len()]);
    }
}
