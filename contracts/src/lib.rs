#![no_std]
use soroban_sdk::{
    contract, contractimpl, symbol_short, Address, BytesN, Env, String, Symbol, Vec,
};

mod admin;
mod aggregator;
mod config;
mod errors;
mod feeders;
mod feeds;
mod ttl;
mod types;

pub use errors::Error;
use types::{Config, DataFeed, Submission};

#[contract]
pub struct PulsarOracle;

#[contractimpl]
impl PulsarOracle {
    /// Runs once, as part of deployment, so the admin is set in the same
    /// transaction that creates the contract. A separate `initialize` call
    /// could be front-run by anyone watching for new deployments.
    pub fn __constructor(env: Env, admin: Address) {
        admin::set_admin(&env, &admin);
        ttl::extend_instance(&env);
    }

    /// Return the current admin
    pub fn admin(env: Env) -> Address {
        admin::get_admin(&env)
    }

    /// Hand admin rights to `new_admin`. Both the current and the new admin
    /// must sign, so control can't be sent to an address nobody holds.
    pub fn set_admin(env: Env, new_admin: Address) {
        let old_admin = admin::require_admin(&env);
        new_admin.require_auth();
        admin::set_admin(&env, &new_admin);
        env.events().publish(
            (symbol_short!("admin"), symbol_short!("changed")),
            (old_admin, new_admin),
        );
        ttl::extend_instance(&env);
    }

    /// Replace this contract's code with an already-uploaded wasm (admin
    /// only). The address and all storage (admin, feeders, feeds, values)
    /// are kept, so consumers don't have to change anything. Upload the new
    /// wasm first with `stellar contract upload` to get its hash.
    pub fn upgrade(env: Env, new_wasm_hash: BytesN<32>) {
        admin::require_admin(&env);
        env.deployer()
            .update_current_contract_wasm(new_wasm_hash.clone());
        env.events()
            .publish((symbol_short!("upgraded"),), new_wasm_hash);
    }

    /// The crate version this code was built from, to confirm an upgrade
    pub fn version(env: Env) -> String {
        String::from_str(&env, env!("CARGO_PKG_VERSION"))
    }

    /// Return the aggregation parameters
    pub fn config(env: Env) -> Config {
        config::get(&env)
    }

    /// Set how many distinct feeders close a round and how long (seconds) a
    /// pending submission stays eligible (admin only). Takes effect on the
    /// next submit to each feed.
    pub fn set_config(env: Env, min_submissions: u32, max_age: u64) -> Result<(), Error> {
        admin::require_admin(&env);
        let new_config = Config {
            min_submissions,
            max_age,
        };
        config::set(&env, &new_config)?;
        env.events().publish(
            (symbol_short!("config"), symbol_short!("updated")),
            (min_submissions, max_age),
        );
        ttl::extend_instance(&env);
        Ok(())
    }

    /// Register a new feed (admin only)
    pub fn register_feed(env: Env, feed_id: Symbol) {
        admin::require_admin(&env);
        if feeds::register_feed(&env, feed_id.clone()) {
            env.events()
                .publish((symbol_short!("feed"), symbol_short!("added")), feed_id);
        }
        ttl::extend_instance(&env);
    }

    /// Deregister a feed (admin only). Its last value and any open round are
    /// deleted, so consumers get `None` instead of a value nobody updates.
    pub fn remove_feed(env: Env, feed_id: Symbol) {
        admin::require_admin(&env);
        if feeds::remove_feed(&env, &feed_id) {
            env.storage().persistent().remove(&feed_id);
            env.storage().temporary().remove(&feed_id);
            env.events()
                .publish((symbol_short!("feed"), symbol_short!("removed")), feed_id);
        }
        ttl::extend_instance(&env);
    }

    /// Authorize a feeder node to submit data (admin only)
    pub fn add_feeder(env: Env, feeder: Address) {
        admin::require_admin(&env);
        if feeders::add_feeder(&env, feeder.clone()) {
            env.events()
                .publish((symbol_short!("feeder"), symbol_short!("added")), feeder);
        }
        ttl::extend_instance(&env);
    }

    /// Revoke a feeder node (admin only). Its pending submissions are
    /// discarded on the next submit to each feed.
    pub fn remove_feeder(env: Env, feeder: Address) {
        admin::require_admin(&env);
        if feeders::remove_feeder(&env, &feeder) {
            env.events()
                .publish((symbol_short!("feeder"), symbol_short!("removed")), feeder);
        }
        ttl::extend_instance(&env);
    }

    /// List all authorized feeders
    pub fn list_feeders(env: Env) -> Vec<Address> {
        feeders::list_feeders(&env)
    }

    /// Whether `feeder` is currently authorized to submit
    pub fn is_feeder(env: Env, feeder: Address) -> bool {
        feeders::list_feeders(&env).contains(&feeder)
    }

    /// Submit a data point for a feed (authorized feeder nodes only)
    pub fn submit(env: Env, feeder: Address, feed_id: Symbol, value: i128) -> Result<(), Error> {
        feeder.require_auth();
        // Feeds are prices; zero or negative means a broken source. Reject it
        // here so one faulty feeder can't drag the median to nonsense.
        if value <= 0 {
            return Err(Error::InvalidValue);
        }
        if !feeds::is_registered(&env, &feed_id) {
            return Err(Error::FeedNotRegistered);
        }
        // Only admin-approved feeders count toward a round. Without this,
        // anyone could generate three addresses and set the median alone.
        let authorized = feeders::list_feeders(&env);
        if !authorized.contains(&feeder) {
            return Err(Error::FeederNotAuthorized);
        }
        // Feeders call this continuously, so it's what keeps the admin and
        // feed registry from being archived.
        ttl::extend_instance(&env);
        let cfg = config::get(&env);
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
        // the next aggregation once it resumes. Submissions from feeders
        // revoked since they submitted are dropped too.
        let mut pending: Vec<Submission> = Vec::new(&env);
        for s in stored.iter() {
            if aggregator::is_fresh(s.timestamp, now, cfg.max_age) && authorized.contains(&s.feeder)
            {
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
        if pending.len() < cfg.min_submissions {
            env.storage().temporary().set(&feed_id, &pending);
            ttl::extend_pending(&env, &feed_id, cfg.max_age);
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
        Ok(())
    }

    /// Read the latest value for a feed, however old it is. Check
    /// `timestamp` before relying on it, or use `get_no_older_than`.
    pub fn get(env: Env, feed_id: Symbol) -> Option<DataFeed> {
        aggregator::read_feed(&env, &feed_id)
    }

    /// Read the latest value for a feed only if it was aggregated within the
    /// last `max_age` seconds. Returns `None` if the feed has no value yet or
    /// its value is older, so consumers can't silently act on a stale price
    /// when feeders stop submitting.
    pub fn get_no_older_than(env: Env, feed_id: Symbol, max_age: u64) -> Option<DataFeed> {
        let feed = aggregator::read_feed(&env, &feed_id)?;
        if aggregator::is_fresh(feed.timestamp, env.ledger().timestamp(), max_age) {
            Some(feed)
        } else {
            None
        }
    }

    /// List all registered feed IDs
    pub fn list_feeds(env: Env) -> Vec<Symbol> {
        feeds::list_feeds(&env)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;

    use super::*;
    use soroban_sdk::symbol_short;
    use soroban_sdk::testutils::{Address as _, Events, Ledger};
    use soroban_sdk::{Env, IntoVal};

    /// Generate a feeder address and authorize it on the contract.
    fn new_feeder(env: &Env, client: &PulsarOracleClient) -> Address {
        let feeder = Address::generate(env);
        client.add_feeder(&feeder);
        feeder
    }

    #[test]
    fn test_register_and_submit() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        let f1 = new_feeder(&env, &client);
        let f2 = new_feeder(&env, &client);
        let f3 = new_feeder(&env, &client);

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
        let admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        client.submit(&new_feeder(&env, &client), &feed_id, &1_050_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_060_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_040_000);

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
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        client.submit(&new_feeder(&env, &client), &feed_id, &1_000_000);
        env.as_contract(&contract_id, || {
            assert_eq!(
                env.storage().temporary().get_ttl(&feed_id),
                ttl::PENDING_TTL
            );
        });

        client.submit(&new_feeder(&env, &client), &feed_id, &1_010_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_020_000);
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
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        let f1 = new_feeder(&env, &client);
        let f2 = new_feeder(&env, &client);
        let f3 = new_feeder(&env, &client);

        // Feeders arrive ~2 minutes apart: still inside the 300 s freshness
        // window, but well past the 16-ledger default temporary TTL.
        let advance = |secs: u64| {
            env.ledger().with_mut(|l| {
                l.timestamp += secs;
                l.sequence_number += (secs / 5) as u32;
            });
        };
        client.submit(&f1, &feed_id, &1_000_000);
        advance(120);
        client.submit(&f2, &feed_id, &1_010_000);
        advance(120);
        client.submit(&f3, &feed_id, &1_020_000);

        let result = client.get(&feed_id).expect("round should aggregate");
        assert_eq!(result.submissions, 3);
        assert_eq!(result.value, 1_010_000);
    }

    #[test]
    fn test_single_feeder_cannot_self_aggregate() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        let attacker = new_feeder(&env, &client);

        // Same feeder submitting repeatedly should only ever occupy one
        // pending slot, so it never reaches the aggregation threshold.
        client.submit(&attacker, &feed_id, &1_000_000);
        client.submit(&attacker, &feed_id, &2_000_000);
        client.submit(&attacker, &feed_id, &3_000_000);
        assert!(client.get(&feed_id).is_none());

        // Two honest feeders join; aggregation now uses the attacker's
        // latest (replaced) value plus the two honest ones.
        let f2 = new_feeder(&env, &client);
        let f3 = new_feeder(&env, &client);
        client.submit(&f2, &feed_id, &2_900_000);
        client.submit(&f3, &feed_id, &3_100_000);

        let result = client.get(&feed_id).expect("feed should exist");
        assert_eq!(result.value, 3_000_000); // median of 3_000_000/2_900_000/3_100_000
    }

    #[test]
    fn test_stale_submission_is_pruned() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        // f1 submits a wildly-off value at t=0, then the feed goes quiet
        // for longer than the 5-minute freshness window.
        let f1 = new_feeder(&env, &client);
        client.submit(&f1, &feed_id, &9_999_999);
        env.ledger().set_timestamp(400);

        // f2, f3, f4 submit once the feed resumes; f1's stale entry should
        // be dropped rather than counted toward the threshold or median.
        let f2 = new_feeder(&env, &client);
        let f3 = new_feeder(&env, &client);
        let f4 = new_feeder(&env, &client);
        client.submit(&f2, &feed_id, &1_000_000);
        assert!(client.get(&feed_id).is_none()); // f1's stale entry was dropped, not counted
        client.submit(&f3, &feed_id, &1_010_000);
        client.submit(&f4, &feed_id, &1_020_000);

        let result = client.get(&feed_id).expect("feed should exist");
        assert_eq!(result.value, 1_010_000); // median of 1_000_000/1_010_000/1_020_000, excludes f1
    }

    #[test]
    fn test_unauthorized_feeder_is_rejected() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        assert_eq!(
            client.try_submit(&Address::generate(&env), &feed_id, &1_000_000),
            Err(Ok(Error::FeederNotAuthorized))
        );
    }

    #[test]
    fn test_add_feeder_requires_admin_auth() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feeder = Address::generate(&env);
        client.add_feeder(&feeder);
        let auths = env.auths();
        assert_eq!(auths.len(), 1);
        assert_eq!(auths[0].0, admin);
    }

    #[test]
    fn test_add_and_remove_feeder() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let f1 = new_feeder(&env, &client);
        let f2 = new_feeder(&env, &client);
        client.add_feeder(&f1); // adding twice is a no-op
        assert_eq!(client.list_feeders().len(), 2);

        client.remove_feeder(&f1);
        client.remove_feeder(&f1); // removing twice is a no-op
        let feeders = client.list_feeders();
        assert_eq!(feeders.len(), 1);
        assert_eq!(feeders.get_unchecked(0), f2);
    }

    #[test]
    fn test_removed_feeder_pending_submission_is_dropped() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        let bad = new_feeder(&env, &client);
        let f2 = new_feeder(&env, &client);
        let f3 = new_feeder(&env, &client);
        let f4 = new_feeder(&env, &client);

        client.submit(&bad, &feed_id, &9_999_999);
        client.submit(&f2, &feed_id, &1_000_000);
        client.remove_feeder(&bad);

        // The revoked feeder's value no longer counts toward the round.
        client.submit(&f3, &feed_id, &1_010_000);
        assert!(client.get(&feed_id).is_none());

        client.submit(&f4, &feed_id, &1_020_000);
        let result = client.get(&feed_id).expect("feed should exist");
        assert_eq!(result.value, 1_010_000); // excludes the revoked 9_999_999
    }

    #[test]
    fn test_default_config_matches_previous_behavior() {
        let env = Env::default();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        assert_eq!(
            client.config(),
            Config {
                min_submissions: 3,
                max_age: 300
            }
        );
    }

    #[test]
    fn test_set_config_changes_round_size() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        client.set_config(&2, &300);
        assert_eq!(env.auths()[0].0, admin);
        let (_, topics, data) = env.events().all().last().expect("event emitted");
        assert_eq!(
            topics,
            (symbol_short!("config"), symbol_short!("updated")).into_val(&env)
        );
        let (min, max_age): (u32, u64) = data.into_val(&env);
        assert_eq!((min, max_age), (2, 300));

        client.submit(&new_feeder(&env, &client), &feed_id, &1_000_000);
        assert!(client.get(&feed_id).is_none());
        client.submit(&new_feeder(&env, &client), &feed_id, &1_010_000);

        let result = client
            .get(&feed_id)
            .expect("two submissions close the round");
        assert_eq!(result.submissions, 2);
        assert_eq!(result.value, 1_005_000); // even count: average of the middle two
    }

    #[test]
    fn test_set_config_changes_freshness_window() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        client.set_config(&3, &60);

        // 100 s is inside the default 300 s window but outside the new 60 s one.
        client.submit(&new_feeder(&env, &client), &feed_id, &9_999_999);
        env.ledger().set_timestamp(100);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_000_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_010_000);
        assert!(client.get(&feed_id).is_none()); // the stale entry was dropped

        client.submit(&new_feeder(&env, &client), &feed_id, &1_020_000);
        assert_eq!(client.get(&feed_id).unwrap().value, 1_010_000);
    }

    #[test]
    fn test_long_freshness_window_extends_pending_ttl() {
        use soroban_sdk::testutils::storage::Temporary as _;

        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        client.set_config(&3, &1_800); // 30 minutes

        client.submit(&new_feeder(&env, &client), &feed_id, &1_000_000);
        env.as_contract(&contract_id, || {
            // 2 × 1800 s at 5 s per ledger
            assert_eq!(env.storage().temporary().get_ttl(&feed_id), 720);
        });
    }

    #[test]
    fn test_even_round_with_extreme_values_does_not_overflow() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        client.set_config(&2, &300);

        client.submit(&new_feeder(&env, &client), &feed_id, &i128::MAX);
        client.submit(&new_feeder(&env, &client), &feed_id, &i128::MAX);
        assert_eq!(client.get(&feed_id).unwrap().value, i128::MAX);
    }

    #[test]
    fn test_set_config_rejects_zero_min_submissions() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        assert_eq!(
            client.try_set_config(&0, &300),
            Err(Ok(Error::InvalidMinSubmissions))
        );
    }

    #[test]
    fn test_set_config_rejects_out_of_range_max_age() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        assert_eq!(
            client.try_set_config(&3, &(config::MAX_MAX_AGE + 1)),
            Err(Ok(Error::InvalidMaxAge))
        );
        assert_eq!(client.try_set_config(&3, &0), Err(Ok(Error::InvalidMaxAge)));
    }

    #[test]
    fn test_register_feed_emits_event_once() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        let (_, topics, data) = env.events().all().last().expect("event emitted");
        assert_eq!(
            topics,
            (symbol_short!("feed"), symbol_short!("added")).into_val(&env)
        );
        let emitted: Symbol = data.into_val(&env);
        assert_eq!(emitted, feed_id);

        // Registering again is a no-op and emits nothing. (`all()` holds
        // only the events of the most recent invocation.)
        client.register_feed(&feed_id);
        assert!(env.events().all().is_empty());
        assert_eq!(client.list_feeds().len(), 1);
    }

    #[test]
    fn test_remove_feed_deletes_value_and_open_round() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        let f1 = new_feeder(&env, &client);
        let f2 = new_feeder(&env, &client);
        let f3 = new_feeder(&env, &client);
        client.submit(&f1, &feed_id, &1_000_000);
        client.submit(&f2, &feed_id, &1_010_000);
        client.submit(&f3, &feed_id, &1_020_000);
        client.submit(&f1, &feed_id, &5_000_000); // opens a new round
        assert!(client.get(&feed_id).is_some());

        client.remove_feed(&feed_id);
        assert_eq!(env.auths()[0].0, admin);
        let (_, topics, _) = env.events().all().last().expect("event emitted");
        assert_eq!(
            topics,
            (symbol_short!("feed"), symbol_short!("removed")).into_val(&env)
        );
        assert!(client.list_feeds().is_empty());
        assert!(client.get(&feed_id).is_none());

        // Re-registering starts clean: the old round's 5_000_000 is gone,
        // so the next round needs three fresh submissions.
        client.register_feed(&feed_id);
        client.submit(&f2, &feed_id, &2_000_000);
        client.submit(&f3, &feed_id, &2_010_000);
        assert!(client.get(&feed_id).is_none());
        client.submit(&f1, &feed_id, &2_020_000);
        assert_eq!(client.get(&feed_id).unwrap().value, 2_010_000);
    }

    #[test]
    fn test_submit_to_removed_feed_is_rejected() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        let feeder = new_feeder(&env, &client);
        client.remove_feed(&feed_id);

        assert_eq!(
            client.try_submit(&feeder, &feed_id, &1_000_000),
            Err(Ok(Error::FeedNotRegistered))
        );
    }

    #[test]
    fn test_remove_unknown_feed_is_noop() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        client.register_feed(&symbol_short!("XLM_USD"));
        client.remove_feed(&symbol_short!("BTC_USD"));
        assert!(env.events().all().is_empty());
        assert_eq!(client.list_feeds().len(), 1);
    }

    #[test]
    fn test_get_no_older_than_rejects_stale_values() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);

        // No value yet.
        assert!(client.get_no_older_than(&feed_id, &60).is_none());

        env.ledger().set_timestamp(1_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_000_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_010_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_020_000);

        // Exactly at the limit still counts as fresh.
        env.ledger().set_timestamp(1_060);
        let feed = client.get_no_older_than(&feed_id, &60).expect("fresh");
        assert_eq!(feed.value, 1_010_000);

        // One second later it's stale, though `get` still returns it.
        env.ledger().set_timestamp(1_061);
        assert!(client.get_no_older_than(&feed_id, &60).is_none());
        assert_eq!(client.get(&feed_id).unwrap().value, 1_010_000);
    }

    #[test]
    fn test_set_admin_transfers_control() {
        let env = Env::default();
        env.mock_all_auths();
        let old_admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&old_admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let new_admin = Address::generate(&env);
        assert_eq!(client.admin(), old_admin);

        client.set_admin(&new_admin);

        // Both the outgoing and incoming admin had to sign.
        let signers: std::vec::Vec<Address> = env.auths().into_iter().map(|(a, _)| a).collect();
        assert_eq!(signers.len(), 2);
        assert!(signers.contains(&old_admin));
        assert!(signers.contains(&new_admin));

        let (_, topics, data) = env.events().all().last().expect("event emitted");
        assert_eq!(
            topics,
            (symbol_short!("admin"), symbol_short!("changed")).into_val(&env)
        );
        let (from, to): (Address, Address) = data.into_val(&env);
        assert_eq!((from, to), (old_admin, new_admin.clone()));

        // Admin-only calls now require the new admin.
        assert_eq!(client.admin(), new_admin);
        client.register_feed(&symbol_short!("XLM_USD"));
        let auths = env.auths();
        assert_eq!(auths.len(), 1);
        assert_eq!(auths[0].0, new_admin);
    }

    /// The release wasm built from this source. CI builds it before running
    /// tests and sets PULSAR_REQUIRE_WASM so tests using it can't be skipped
    /// there; locally they're skipped until you run
    /// `cargo build --target wasm32v1-none --release`.
    fn release_wasm() -> Option<std::vec::Vec<u8>> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../target/wasm32v1-none/release/pulsar_contracts.wasm"
        );
        match std::fs::read(path) {
            Ok(bytes) => Some(bytes),
            Err(e) if std::env::var_os("PULSAR_REQUIRE_WASM").is_some() => {
                panic!("PULSAR_REQUIRE_WASM is set but {path} could not be read: {e}")
            }
            Err(_) => {
                std::eprintln!("skipping: release wasm not built ({path})");
                None
            }
        }
    }

    #[test]
    fn test_release_wasm_runs_in_soroban_vm() {
        let Some(wasm) = release_wasm() else { return };

        // Uploading validates the module against the features the Soroban
        // VM supports; a wasm32-unknown-unknown build fails right here.
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(wasm.as_slice(), (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_000_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_010_000);
        client.submit(&new_feeder(&env, &client), &feed_id, &1_020_000);
        assert_eq!(client.get(&feed_id).unwrap().value, 1_010_000);
    }

    #[test]
    fn test_upgrade_keeps_address_and_state() {
        let Some(wasm) = release_wasm() else { return };

        let env = Env::default();
        env.mock_all_auths();
        // The test env charges every call in this test to one budget; on the
        // network each transaction gets its own. ~15 wasm calls exceed the
        // default limit cumulatively, not individually.
        env.cost_estimate().budget().reset_unlimited();
        let admin = Address::generate(&env);
        let contract_id = env.register(wasm.as_slice(), (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        let f1 = new_feeder(&env, &client);
        let f2 = new_feeder(&env, &client);
        let f3 = new_feeder(&env, &client);
        client.submit(&f1, &feed_id, &1_000_000);
        client.submit(&f2, &feed_id, &1_010_000);
        client.submit(&f3, &feed_id, &1_020_000);

        let new_hash = env.deployer().upload_contract_wasm(wasm.as_slice());
        client.upgrade(&new_hash);
        assert_eq!(env.auths()[0].0, admin);
        let (_, topics, data) = env.events().all().last().expect("event emitted");
        assert_eq!(topics, (symbol_short!("upgraded"),).into_val(&env));
        let emitted: BytesN<32> = data.into_val(&env);
        assert_eq!(emitted, new_hash);

        // Same address, same state, still accepting rounds.
        assert_eq!(
            client.version(),
            String::from_str(&env, env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(client.admin(), admin);
        assert_eq!(client.list_feeders().len(), 3);
        assert_eq!(client.get(&feed_id).unwrap().value, 1_010_000);
        client.submit(&f1, &feed_id, &2_000_000);
        client.submit(&f2, &feed_id, &2_010_000);
        client.submit(&f3, &feed_id, &2_020_000);
        assert_eq!(client.get(&feed_id).unwrap().value, 2_010_000);
    }

    #[test]
    fn test_upgrade_requires_admin() {
        use soroban_sdk::testutils::{MockAuth, MockAuthInvoke};

        let env = Env::default();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let attacker = Address::generate(&env);
        let hash = BytesN::from_array(&env, &[7; 32]);
        let result = client
            .mock_auths(&[MockAuth {
                address: &attacker,
                invoke: &MockAuthInvoke {
                    contract: &contract_id,
                    fn_name: "upgrade",
                    args: (hash.clone(),).into_val(&env),
                    sub_invokes: &[],
                },
            }])
            .try_upgrade(&hash);
        assert!(result.is_err());
    }

    #[test]
    fn test_version_matches_crate() {
        let env = Env::default();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);
        assert_eq!(client.version(), String::from_str(&env, "0.1.0"));
    }

    #[test]
    fn test_set_admin_requires_new_admin_signature() {
        use soroban_sdk::testutils::{MockAuth, MockAuthInvoke};

        let env = Env::default();
        let old_admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&old_admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let new_admin = Address::generate(&env);

        // Only the current admin signs: the transfer must be refused.
        let result = client
            .mock_auths(&[MockAuth {
                address: &old_admin,
                invoke: &MockAuthInvoke {
                    contract: &contract_id,
                    fn_name: "set_admin",
                    args: (new_admin.clone(),).into_val(&env),
                    sub_invokes: &[],
                },
            }])
            .try_set_admin(&new_admin);
        assert!(result.is_err());
        assert_eq!(client.admin(), old_admin);
    }

    #[test]
    fn test_admin_is_set_at_deploy_and_cannot_be_claimed() {
        let env = Env::default();
        env.mock_all_auths();
        let admin = Address::generate(&env);
        let contract_id = env.register(PulsarOracle, (&admin,));
        let client = PulsarOracleClient::new(&env, &contract_id);
        assert_eq!(client.admin(), admin);

        // There's no initialize entry point left for someone to call between
        // deployment and setup.
        let attacker = Address::generate(&env);
        let result = env.try_invoke_contract::<(), soroban_sdk::Error>(
            &contract_id,
            &Symbol::new(&env, "initialize"),
            (attacker,).into_val(&env),
        );
        assert!(result.is_err());
        assert_eq!(client.admin(), admin);
    }

    #[test]
    fn test_submit_rejects_zero_value() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);
        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        let feeder = new_feeder(&env, &client);
        assert_eq!(
            client.try_submit(&feeder, &feed_id, &0),
            Err(Ok(Error::InvalidValue))
        );
    }

    #[test]
    fn test_submit_rejects_negative_value() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);
        let feed_id = symbol_short!("XLM_USD");
        client.register_feed(&feed_id);
        let feeder = new_feeder(&env, &client);
        assert_eq!(
            client.try_submit(&feeder, &feed_id, &-1),
            Err(Ok(Error::InvalidValue))
        );
    }

    #[test]
    fn test_is_feeder_tracks_the_allowlist() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(PulsarOracle, (Address::generate(&env),));
        let client = PulsarOracleClient::new(&env, &contract_id);

        let feeder = Address::generate(&env);
        assert!(!client.is_feeder(&feeder));
        client.add_feeder(&feeder);
        assert!(client.is_feeder(&feeder));
        assert!(!client.is_feeder(&Address::generate(&env)));
        client.remove_feeder(&feeder);
        assert!(!client.is_feeder(&feeder));
    }
}
