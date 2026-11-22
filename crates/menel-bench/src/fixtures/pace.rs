//! Output pacing.

use std::thread;
use std::time::{Duration, Instant};

/// Default number of units between clock checks.
const DEFAULT_CHECK_EVERY: u64 = 64;

/// Throttles a producer to a target number of units (lines, frames) per second.
///
/// The clock is only consulted every `check_every` units so pacing adds negligible overhead.
/// A rate of 0 means unlimited: the pacer never sleeps.
#[derive(Debug)]
pub struct Pacer {
    rate: u64,
    check_every: u64,
    start: Instant,
}

impl Pacer {
    /// Creates a pacer for `rate_per_sec` units per second (0 = unlimited), checking every 64
    /// units.
    pub fn new(rate_per_sec: u64) -> Self {
        Self::with_check_every(rate_per_sec, DEFAULT_CHECK_EVERY)
    }

    /// Like [`Pacer::new`] but checks the clock every `check_every` units (minimum 1).
    pub fn with_check_every(rate_per_sec: u64, check_every: u64) -> Self {
        Self {
            rate: rate_per_sec,
            check_every: check_every.max(1),
            start: Instant::now(),
        }
    }

    /// Returns true when pacing is active (rate is not 0).
    pub fn is_limited(&self) -> bool {
        self.rate != 0
    }

    /// Reports that `units_done` units have been produced in total. If this is a check point
    /// and the producer is ahead of schedule, sleeps until `start + units_done / rate`.
    ///
    /// Returns true when the clock was checked, so the caller can flush buffered output.
    pub fn tick(&mut self, units_done: u64) -> bool {
        if self.rate == 0 || !units_done.is_multiple_of(self.check_every) {
            return false;
        }
        self.sleep_until_due(units_done);
        true
    }

    /// Sleeps until `units_done` units are due, regardless of the check interval. Call after
    /// the last unit so the total duration matches the target rate.
    pub fn finish(&mut self, units_done: u64) {
        if self.rate != 0 {
            self.sleep_until_due(units_done);
        }
    }

    fn sleep_until_due(&self, units_done: u64) {
        let due = Duration::from_secs_f64(units_done as f64 / self.rate as f64);
        if let Some(wait) = due.checked_sub(self.start.elapsed()) {
            thread::sleep(wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unlimited_never_sleeps() {
        let mut p = Pacer::new(0);
        let t = Instant::now();
        for i in 0..10_000 {
            assert!(!p.tick(i));
        }
        p.finish(10_000);
        assert!(t.elapsed() < Duration::from_millis(500));
        assert!(!p.is_limited());
    }

    #[test]
    fn limited_sleeps_to_schedule() {
        let mut p = Pacer::with_check_every(100, 1);
        let t = Instant::now();
        assert!(p.tick(10));
        assert!(t.elapsed() >= Duration::from_millis(95));
    }

    #[test]
    fn checks_only_on_interval() {
        let mut p = Pacer::new(1_000_000);
        assert!(!p.tick(1));
        assert!(!p.tick(63));
        assert!(p.tick(64));
    }
}
