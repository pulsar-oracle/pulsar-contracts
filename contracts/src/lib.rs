#![no_std]
use soroban_sdk::{contract, contractimpl, symbol_short, Address, Env, Symbol, Vec};

mod admin;
mod aggregator;
mod feeds;
mod ttl;
mod types;

use types::{DataFeed, Submission};

#[contract]
pub struct PulsarOracle;

#[contractimpl]
impl PulsarOracle {
    /// Set the contract admin. Can only be called once.
    pub fn initialize(env: Env, admin: Address) {
        admin::initialize(&env, admin);
        ttl::extend_instance(&env);
    }

    /// Register a new feed (admin only)
    pub fn register_feed(env: Env, feed_id: Symbol) {
        admin::require_admin(&env);
        feeds::register_feed(&env, feed_id);
        ttl::extend_instance(&env);
    }

    /// Submit a data point for a feed (feeder nodes call this)
    pub fn submit(env: Env, feeder: Address, feed_id: Symbol, value: i128) {
        feeder.require_auth();
        assert!(feeds::is_registered(&env, &feed_id), "feed not registered");
        // Feeders call this continuously, so it's what keeps the admin and
        // feed registry from being archived.
        ttl::extend_instance(&env);
        let now = env.ledger().timestamp();
        let submission = Submission {
            feeder,
            value,
            timestamp: now,
        };
        let stored: Vec<Submission> = env
            .storage()
            .temporary()
            .get(&feed_id)
            .unwrap_or(Vec::new(&env));

        // Drop stale pending submissions before considering this one, so a
        // feed that goes quiet for a while can't have old data mixed into
        // the next aggregation once it resumes.
        let mut pending: Vec<Submission> = Vec::new(&env);
        for s in stored.iter() {
            if aggregator::is_fresh(s.timestamp, now) {
                pending.push_back(s);
            }
        }

        // Replace this feeder's existing pending submission (if any) rather
        // than appending, so one feeder can't pad the round with repeated
        // calls and single-handedly control the median.
        let mut existing_idx = None;
        for i in 0..pending.len() {
            if pending.get_unchecked(i).feeder == submission.feeder {
                existing_idx = Some(i);
                break;
            }
        }
        match existing_idx {
            Some(i) => pending.set(i, submission),
            None => pending.push_back(submission),
        }

        // Aggregate once we have enough submissions; otherwise keep the
        // round pending long enough for the remaining feeders to arrive.
        if pending.len() < 3 {
            env.storage().temporary().set(&feed_id, &pending);
            ttl::extend_pending(&env, &feed_id);
        } else {
            let aggregated = aggregator::aggregate(&env, &pending);
            aggregator::store_feed(&env, &feed_id, aggregated, pending.len());
            env.storage().temporary().remove(&feed_id);

            // Let indexers and off-chain consumers watch for new values
            // without polling `get`.
            env.events().publish(
                (symbol_short!("updated"), feed_id),
                (aggregated, pending.len()),
            );
        }
    }

    /// Read the latest value for a feed
    pub fn get(env: Env, feed_id: Symbol) -> Option<DataFeed> {
        aggregator::read_feed(&env, &feed_id)
    }

    /// List all registered feed IDs
    pub fn list_feeds(env: Env) -> Vec<Symbol> {
        feeds::list_feeds(&env)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_sdk::symbol_short;
    use soroban_sdk::testutils::{Address as _, Events, Ledger};
    use soroban_sdk::{Env, IntoVal};

    #[test]
    fn test_register_and_submit() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, PulsarOracle);
        let client = PulsarOracleClient::new(&env, &contract_id);

        let admin = Address::generate(&env);
        client.initialize(&admin);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        let f1 = Address::generate(&env);
        let f2 = Address::generate(&env);
        let f3 = Address::generate(&env);

        client.submit(&f1, &feed_id, &1_050_000);
        client.submit(&f2, &feed_id, &1_060_000);
        client.submit(&f3, &feed_id, &1_040_000);

        let result = client.get(&feed_id).expect("feed should exist");
        assert_eq!(result.value, 1_050_000); // median
    }

    #[test]
    fn test_aggregation_emits_updated_event() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, PulsarOracle);
        let client = PulsarOracleClient::new(&env, &contract_id);

        let admin = Address::generate(&env);
        client.initialize(&admin);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        client.submit(&Address::generate(&env), &feed_id, &1_050_000);
        client.submit(&Address::generate(&env), &feed_id, &1_060_000);
        client.submit(&Address::generate(&env), &feed_id, &1_040_000);

        let (emitter, topics, data) = env.events().all().last().expect("event emitted");
        assert_eq!(emitter, contract_id);
        assert_eq!(topics, (symbol_short!("updated"), feed_id).into_val(&env));
        let (value, submissions): (i128, u32) = data.into_val(&env);
        assert_eq!(value, 1_050_000);
        assert_eq!(submissions, 3);
    }

    #[test]
    fn test_storage_ttls_are_extended() {
        use soroban_sdk::testutils::storage::{Instance as _, Persistent as _, Temporary as _};

        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, PulsarOracle);
        let client = PulsarOracleClient::new(&env, &contract_id);

        client.initialize(&Address::generate(&env));
        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        client.submit(&Address::generate(&env), &feed_id, &1_000_000);
        env.as_contract(&contract_id, || {
            assert_eq!(
                env.storage().temporary().get_ttl(&feed_id),
                ttl::PENDING_TTL
            );
        });

        client.submit(&Address::generate(&env), &feed_id, &1_010_000);
        client.submit(&Address::generate(&env), &feed_id, &1_020_000);
        env.as_contract(&contract_id, || {
            assert_eq!(
                env.storage().persistent().get_ttl(&feed_id),
                ttl::FEED_BUMP_AMOUNT
            );
            assert_eq!(
                env.storage().instance().get_ttl(),
                ttl::INSTANCE_BUMP_AMOUNT
            );
        });
    }

    #[test]
    fn test_pending_round_survives_past_min_temp_ttl() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, PulsarOracle);
        let client = PulsarOracleClient::new(&env, &contract_id);

        client.initialize(&Address::generate(&env));
        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        // Feeders arrive ~2 minutes apart: still inside the 300 s freshness
        // window, but well past the 16-ledger default temporary TTL.
        let advance = |secs: u64| {
            env.ledger().with_mut(|l| {
                l.timestamp += secs;
                l.sequence_number += (secs / 5) as u32;
            });
        };
        client.submit(&Address::generate(&env), &feed_id, &1_000_000);
        advance(120);
        client.submit(&Address::generate(&env), &feed_id, &1_010_000);
        advance(120);
        client.submit(&Address::generate(&env), &feed_id, &1_020_000);

        let result = client.get(&feed_id).expect("round should aggregate");
        assert_eq!(result.submissions, 3);
        assert_eq!(result.value, 1_010_000);
    }

    #[test]
    fn test_single_feeder_cannot_self_aggregate() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, PulsarOracle);
        let client = PulsarOracleClient::new(&env, &contract_id);

        let admin = Address::generate(&env);
        client.initialize(&admin);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        let attacker = Address::generate(&env);

        // Same feeder submitting repeatedly should only ever occupy one
        // pending slot, so it never reaches the aggregation threshold.
        client.submit(&attacker, &feed_id, &1_000_000);
        client.submit(&attacker, &feed_id, &2_000_000);
        client.submit(&attacker, &feed_id, &3_000_000);
        assert!(client.get(&feed_id).is_none());

        // Two honest feeders join; aggregation now uses the attacker's
        // latest (replaced) value plus the two honest ones.
        let f2 = Address::generate(&env);
        let f3 = Address::generate(&env);
        client.submit(&f2, &feed_id, &2_900_000);
        client.submit(&f3, &feed_id, &3_100_000);

        let result = client.get(&feed_id).expect("feed should exist");
        assert_eq!(result.value, 3_000_000); // median of 3_000_000/2_900_000/3_100_000
    }

    #[test]
    fn test_stale_submission_is_pruned() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, PulsarOracle);
        let client = PulsarOracleClient::new(&env, &contract_id);

        let admin = Address::generate(&env);
        client.initialize(&admin);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        // f1 submits a wildly-off value at t=0, then the feed goes quiet
        // for longer than the 5-minute freshness window.
        let f1 = Address::generate(&env);
        client.submit(&f1, &feed_id, &9_999_999);
        env.ledger().set_timestamp(400);

        // f2, f3, f4 submit once the feed resumes; f1's stale entry should
        // be dropped rather than counted toward the threshold or median.
        let f2 = Address::generate(&env);
        let f3 = Address::generate(&env);
        let f4 = Address::generate(&env);
        client.submit(&f2, &feed_id, &1_000_000);
        assert!(client.get(&feed_id).is_none()); // f1's stale entry was dropped, not counted
        client.submit(&f3, &feed_id, &1_010_000);
        client.submit(&f4, &feed_id, &1_020_000);

        let result = client.get(&feed_id).expect("feed should exist");
        assert_eq!(result.value, 1_010_000); // median of 1_000_000/1_010_000/1_020_000, excludes f1
    }

    #[test]
    #[should_panic(expected = "contract not initialized")]
    fn test_register_feed_before_initialize_panics() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, PulsarOracle);
        let client = PulsarOracleClient::new(&env, &contract_id);

        client.register_feed(&symbol_short!("XLM_USD"));
    }

    #[test]
    #[should_panic(expected = "already initialized")]
    fn test_initialize_twice_panics() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register_contract(None, PulsarOracle);
        let client = PulsarOracleClient::new(&env, &contract_id);

        let admin = Address::generate(&env);
        client.initialize(&admin);
        client.initialize(&admin);
    }
}
