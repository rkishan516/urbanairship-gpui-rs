use std::time::Duration;

use rand::Rng;

const FIRST: Duration = Duration::from_secs(1);
const LONGEST: Duration = Duration::from_secs(5 * 60);

/// Doubles with every failure in a row. Half of it is random, so that clients which lost the
/// same server do not return at the same moment.
pub(crate) fn delay(earlier_failures: u32) -> Duration {
    let ceiling = FIRST
        .saturating_mul(2u32.saturating_pow(earlier_failures))
        .min(LONGEST);
    ceiling.mul_f64(rand::rng().random_range(0.5..=1.0))
}
