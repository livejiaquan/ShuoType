//! Better-microphone hint policy. Only RMS numbers cross the capture boundary.

pub const START_DELAY_MS: u64 = 1000;
pub const OPEN_INTERVAL_MS: u64 = 500;
pub const SAMPLE_INTERVAL_MS: u64 = 50;
const SAMPLE_COUNT: usize = 500 / SAMPLE_INTERVAL_MS as usize;

pub fn better_microphone(current: f64, candidates: &[f64]) -> Option<usize> {
    if !current.is_finite() || current < 0.0 {
        return None;
    }
    let mut best = None;
    for (index, &candidate) in candidates.iter().enumerate() {
        if candidate.is_finite()
            && candidate >= 0.01
            && (current < 0.01 || candidate / current >= 1.5)
            && best.is_none_or(|previous: usize| candidate > candidates[previous])
        {
            best = Some(index);
        }
    }
    best
}

/// Persist the attempt BEFORE enumerating/opening candidates, even if none work.
pub fn attempt_due(now: u64, last: Option<u64>) -> bool {
    last.is_none_or(|last| now.saturating_sub(last) >= 24 * 60 * 60)
}

pub fn hint_text(name: &str) -> String {
    format!("檢測到更好的麥克風 · {name}")
}

/// Index 0 is the main stream; the remaining indices are candidates.
/// A failed main stream or cancelled wait discards the whole comparison.
pub fn compare(
    count: usize,
    mut read: impl FnMut(usize) -> Option<f64>,
    mut wait: impl FnMut() -> bool,
) -> Option<usize> {
    let mut sums = vec![0.0; count + 1];
    for _ in 0..SAMPLE_COUNT {
        sums[0] += read(0)?;
        for (index, sum) in sums.iter_mut().enumerate().skip(1) {
            *sum += read(index).unwrap_or(f64::NAN);
        }
        if !wait() {
            return None;
        }
    }
    for sum in &mut sums {
        *sum /= SAMPLE_COUNT as f64;
    }
    better_microphone(sums[0], &sums[1..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_boundary_is_inclusive_for_candidate() {
        assert_eq!(better_microphone(0.009, &[0.0099, 0.01]), Some(1));
        assert_eq!(better_microphone(0.01, &[0.0149]), None);
    }

    #[test]
    fn ratio_boundary_and_loudest_candidate() {
        assert_eq!(better_microphone(0.02, &[0.02999]), None);
        assert_eq!(better_microphone(0.02, &[0.03]), Some(0));
        assert_eq!(better_microphone(0.02, &[0.03, 0.04, 0.04]), Some(1));
    }

    #[test]
    fn invalid_or_missing_measurements_never_suggest() {
        assert_eq!(better_microphone(0.0, &[]), None);
        assert_eq!(better_microphone(f64::NAN, &[1.0]), None);
        assert_eq!(
            better_microphone(0.0, &[f64::NAN, f64::INFINITY, -1.0]),
            None
        );
    }

    #[test]
    fn cooldown_is_exactly_one_day_and_clock_rollback_stays_throttled() {
        assert!(attempt_due(100, None));
        assert!(!attempt_due(86_499, Some(100)));
        assert!(!attempt_due(86_399 + 100, Some(100)));
        assert!(attempt_due(86_400 + 100, Some(100)));
        assert!(!attempt_due(99, Some(100)));
    }

    #[test]
    fn comparison_averages_ten_unsmoothed_measurements_and_waits_after_each() {
        let mut ticks = 0;
        let result = compare(
            2,
            |index| Some(if index == 0 { 0.02 } else { 0.03 }),
            || {
                ticks += 1;
                true
            },
        );
        assert_eq!(result, Some(0));
        assert_eq!(ticks, 10);
    }

    #[test]
    fn cancellation_and_stream_failure_discard_partial_comparison() {
        assert_eq!(compare(1, |_| Some(0.02), || false), None);
        assert_eq!(compare(1, |_| None, || true), None);
        // One broken candidate must not suppress another working candidate.
        assert_eq!(
            compare(
                2,
                |i| match i {
                    0 => Some(0.01),
                    1 => None,
                    _ => Some(0.02),
                },
                || true
            ),
            Some(1)
        );
    }

    #[test]
    fn hint_uses_exact_traditional_chinese_copy() {
        assert_eq!(hint_text("USB"), "檢測到更好的麥克風 · USB");
    }
}
