//! Exponential backoff with deterministic jitter for transient sync failures.

use std::time::Duration;

/// Computes capped exponential backoff (`1s -> 2s -> 4s ... -> 5m`) with pseudo-jitter.
#[must_use]
pub fn compute_backoff(attempt: u32, jitter_seed: u64) -> Duration {
    let shift = attempt.min(9);
    let base_secs = 1u64.checked_shl(shift).unwrap_or(300).min(300);
    let jitter_window = (base_secs / 4).max(1);
    let offset = jitter_seed % jitter_window;
    Duration::from_secs(base_secs.saturating_add(offset).min(300))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_is_bounded_at_five_minutes() {
        assert!(compute_backoff(0, 0).as_secs() >= 1);
        assert!(compute_backoff(20, 999).as_secs() <= 300);
    }
}
