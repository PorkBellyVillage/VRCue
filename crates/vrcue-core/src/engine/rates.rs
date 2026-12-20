//! Aggregate in fixed wall-clock intervals. A new sample must never move a
//! completed minute's traffic into the previous minute.
use super::Core;
use std::collections::VecDeque;

type Sample = (i64, u64, u64);
const POINTS: usize = 60;

impl Core {
    pub fn chart(&self, seconds: u32) -> Vec<Sample> {
        aggregate(&self.rates.lock(), seconds)
    }
}

fn aggregate(rates: &VecDeque<Sample>, seconds: u32) -> Vec<Sample> {
    let Some(&(last, _, _)) = rates.back() else {
        return vec![];
    };
    let width = i64::from(seconds.clamp(60, 3600) / POINTS as u32);
    if width == 1 {
        return rates
            .range(rates.len().saturating_sub(POINTS)..)
            .copied()
            .collect();
    }
    let stride = width * 1000;
    let end = last.div_euclid(stride) * stride;
    let start = end - (POINTS as i64 - 1) * stride;
    let mut samples = (0..POINTS)
        .map(|i| (start + i as i64 * stride, 0, 0))
        .collect::<Vec<Sample>>();
    for &(ts, down, served) in rates.iter().rev() {
        if ts < start {
            break;
        }
        if let Some(bucket) = samples.get_mut(((ts - start) / stride) as usize) {
            bucket.1 = bucket.1.saturating_add(down);
            bucket.2 = bucket.2.saturating_add(served);
        }
    }
    // Normalize open and completed buckets to the same interval. A burst at
    // second one won't rescale the entire hour and decay for 59 seconds.
    for (_, down, served) in &mut samples {
        *down /= width as u64;
        *served /= width as u64;
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_last_bucket_changes_until_the_boundary() {
        for (window, step) in [(300, 5), (3600, 60)] {
            let mut rates = VecDeque::from([(step * 1000 - 4, 600, 0), (step * 1000 + 1, 0, 1200)]);
            let first = aggregate(&rates, window);
            assert_eq!(first[58].1, 600 / step as u64);
            for i in 1..step {
                rates.push_back(((step + i) * 1000 + 3, 0, 0));
                assert_eq!(aggregate(&rates, window), first);
            }
            rates.push_back((2 * step * 1000, 60, 120));
            let next = aggregate(&rates, window);
            assert_eq!(first[1..], next[..59]);
            assert_eq!(
                next[59],
                (2 * step * 1000, 60 / step as u64, 120 / step as u64)
            );
        }
    }
    #[test]
    fn gaps_and_old_samples_never_shift_recent_activity() {
        let rates = VecDeque::from([(1, 9999, 9999), (3540000, 600, 0), (3660000, 60, 60)]);
        let history = aggregate(&rates, 3600);
        assert_eq!(history.len(), 60);
        assert_eq!(history[57], (3540000, 10, 0));
        assert_eq!(history[58], (3600000, 0, 0));
        assert_eq!(aggregate(&rates, 60), Vec::from(rates));
    }
}
