use crate::types::{DataFeed, Submission};
use soroban_sdk::{Env, Symbol, Vec};

/// Collect raw submissions and compute the median value
pub fn aggregate(env: &Env, submissions: &Vec<Submission>) -> i128 {
    if submissions.is_empty() {
        return 0;
    }
    let mut values: Vec<i128> = Vec::new(env);
    for s in submissions.iter() {
        let idx = match values.binary_search(s.value) {
            Ok(i) | Err(i) => i,
        };
        values.insert(idx, s.value);
    }
    let mid = values.len() / 2;
    if values.len().is_multiple_of(2) {
        midpoint(values.get_unchecked(mid - 1), values.get_unchecked(mid))
    } else {
        values.get_unchecked(mid)
    }
}

/// `(a + b) / 2` (rounded toward zero) without overflowing when `a + b`
/// exceeds the i128 range.
fn midpoint(a: i128, b: i128) -> i128 {
    a / 2 + b / 2 + (a % 2 + b % 2) / 2
}

/// Persist the aggregated feed result to storage
pub fn store_feed(env: &Env, feed_id: &Symbol, value: i128, submissions: u32) {
    let feed = DataFeed {
        feed_id: feed_id.clone(),
        value,
        timestamp: env.ledger().timestamp(),
        submissions,
    };
    env.storage().persistent().set(feed_id, &feed);
    crate::ttl::extend_feed(env, feed_id);
}

/// Read the latest aggregated value for a feed
pub fn read_feed(env: &Env, feed_id: &Symbol) -> Option<DataFeed> {
    env.storage().persistent().get(feed_id)
}

/// Whether a submission is still within the configured freshness window
pub fn is_fresh(submission_ts: u64, current_ts: u64, max_age: u64) -> bool {
    current_ts.saturating_sub(submission_ts) <= max_age
}

#[cfg(test)]
mod tests {
    use super::{aggregate, midpoint};
    use crate::types::Submission;
    use soroban_sdk::testutils::Address as _;
    use soroban_sdk::{Address, Env, Vec};

    fn median_of(values: &[i128]) -> i128 {
        let env = Env::default();
        let feeder = Address::generate(&env);
        let mut subs: Vec<Submission> = Vec::new(&env);
        for &value in values {
            subs.push_back(Submission {
                feeder: feeder.clone(),
                value,
                timestamp: 0,
            });
        }
        aggregate(&env, &subs)
    }

    #[test]
    fn median_ignores_input_order() {
        assert_eq!(median_of(&[5, 1, 3]), 3);
        assert_eq!(median_of(&[1, 3, 5]), 3);
        assert_eq!(median_of(&[3, 5, 1]), 3);
    }

    #[test]
    fn median_resists_a_single_outlier() {
        assert_eq!(
            median_of(&[1_000_000, 1_010_000, 999_999_999_999]),
            1_010_000
        );
        assert_eq!(median_of(&[1, 1_010_000, 1_020_000]), 1_010_000);
    }

    #[test]
    fn median_handles_duplicates_even_rounds_and_empty() {
        assert_eq!(median_of(&[7, 7, 7, 7]), 7);
        assert_eq!(median_of(&[1, 2, 3, 4]), 2); // (2 + 3) / 2 rounded toward zero
        assert_eq!(median_of(&[42]), 42);
        assert_eq!(median_of(&[]), 0);
    }

    #[test]
    fn midpoint_matches_naive_average_for_small_values() {
        for (a, b) in [(2, 3), (3, 3), (-3, -2), (-3, 3), (-3, -3), (0, 1), (-1, 0)] {
            assert_eq!(midpoint(a, b), (a + b) / 2, "midpoint({a}, {b})");
        }
    }

    #[test]
    fn midpoint_does_not_overflow() {
        assert_eq!(midpoint(i128::MAX, i128::MAX), i128::MAX);
        assert_eq!(midpoint(i128::MIN, i128::MIN), i128::MIN);
        assert_eq!(midpoint(i128::MAX - 1, i128::MAX), i128::MAX - 1);
    }
}
