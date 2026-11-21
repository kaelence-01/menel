//! Latency statistics (nearest-rank percentiles) and a deterministic jitter generator.

/// Nearest-rank percentile `p` (1..=100) of an ascending-sorted slice; `None` when empty.
pub fn percentile(sorted: &[f64], p: u32) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (p as usize * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

/// Summary of one run.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    /// Samples with status `ok` that contributed to the statistics.
    pub ok: usize,
    /// Samples that timed out.
    pub timeouts: usize,
    /// Samples whose echo did not return to the baseline.
    pub restore_fail: usize,
    /// Iterations skipped because the region was not static.
    pub unstable: usize,
    /// Minimum latency in ms.
    pub min: f64,
    /// Mean latency in ms.
    pub mean: f64,
    /// Median latency in ms.
    pub p50: f64,
    /// 95th percentile in ms.
    pub p95: f64,
    /// 99th percentile in ms.
    pub p99: f64,
    /// Maximum latency in ms.
    pub max: f64,
}

/// Computes percentiles over the `ok` latencies; `None` when there are none.
pub fn summarize(
    ok_latencies: &[f64],
    timeouts: usize,
    restore_fail: usize,
    unstable: usize,
) -> Option<Summary> {
    let mut sorted = ok_latencies.to_vec();
    sorted.sort_by(f64::total_cmp);
    let (&min, &max) = (sorted.first()?, sorted.last()?);
    Some(Summary {
        ok: sorted.len(),
        timeouts,
        restore_fail,
        unstable,
        min,
        mean: sorted.iter().sum::<f64>() / sorted.len() as f64,
        p50: percentile(&sorted, 50)?,
        p95: percentile(&sorted, 95)?,
        p99: percentile(&sorted, 99)?,
        max,
    })
}

/// Maximum number of consecutive unstable iterations tolerated before aborting.
pub const MAX_CONSECUTIVE_UNSTABLE: usize = 3;

/// Counts consecutive unstable iterations.
#[derive(Debug, Default)]
pub struct UnstableRun(usize);

impl UnstableRun {
    /// Records one iteration; returns `true` when the consecutive limit is reached.
    pub fn record(&mut self, unstable: bool) -> bool {
        self.0 = if unstable { self.0 + 1 } else { 0 };
        self.0 >= MAX_CONSECUTIVE_UNSTABLE
    }
}

/// Small deterministic linear congruential generator (no external dependencies).
#[derive(Debug, Clone)]
pub struct Lcg(u64);

impl Lcg {
    /// Creates a generator with a fixed seed.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Next value uniformly distributed in `[0, 1)`.
    pub fn next_unit(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }

    /// `base` scaled by a random factor in `[0.8, 1.2)` (plus or minus 20 %).
    pub fn jitter(&mut self, base: f64) -> f64 {
        base * (0.8 + 0.4 * self.next_unit())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one_to(n: usize) -> Vec<f64> {
        (1..=n).map(|v| v as f64).collect()
    }

    #[test]
    fn nearest_rank_of_1_to_100() {
        let v = one_to(100);
        assert_eq!(percentile(&v, 50), Some(50.0));
        assert_eq!(percentile(&v, 95), Some(95.0));
        assert_eq!(percentile(&v, 99), Some(99.0));
    }

    #[test]
    fn single_value_and_empty() {
        assert_eq!(percentile(&[7.5], 50), Some(7.5));
        assert_eq!(percentile(&[7.5], 99), Some(7.5));
        assert_eq!(percentile(&[], 50), None);
        assert_eq!(summarize(&[], 3, 0, 0), None);
    }

    #[test]
    fn small_sets_round_up() {
        let v = one_to(10);
        assert_eq!(percentile(&v, 50), Some(5.0));
        assert_eq!(percentile(&v, 95), Some(10.0));
    }

    #[test]
    fn summary_values() {
        let s = summarize(&[3.0, 1.0, 2.0], 1, 2, 4).unwrap();
        assert_eq!((s.ok, s.timeouts, s.restore_fail, s.unstable), (3, 1, 2, 4));
        assert_eq!((s.min, s.max, s.mean, s.p50), (1.0, 3.0, 2.0, 2.0));
    }

    #[test]
    fn unstable_run_needs_three_in_a_row() {
        let mut u = UnstableRun::default();
        assert!(!u.record(true));
        assert!(!u.record(true));
        assert!(!u.record(false));
        assert!(!u.record(true));
        assert!(!u.record(true));
        assert!(u.record(true));
    }

    #[test]
    fn lcg_is_deterministic_and_bounded() {
        let (mut a, mut b) = (Lcg::new(42), Lcg::new(42));
        for _ in 0..1000 {
            let x = a.jitter(100.0);
            assert_eq!(x, b.jitter(100.0));
            assert!((80.0..120.0).contains(&x));
        }
    }
}
