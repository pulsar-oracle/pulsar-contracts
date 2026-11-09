//! Storage TTL (time-to-live) policy.
//!
//! Soroban entries are archived once their TTL runs out, so every write
//! extends the lifetime of the data it touches. Ledgers close roughly every
//! 5 seconds.

use soroban_sdk::{Env, Symbol};

const DAY_IN_LEDGERS: u32 = 17_280;

/// Instance storage (admin + feed registry) lives for ~30 days past the
/// last write and is bumped whenever it has less than ~29 days left.
pub const INSTANCE_BUMP_AMOUNT: u32 = 30 * DAY_IN_LEDGERS;
pub const INSTANCE_LIFETIME_THRESHOLD: u32 = INSTANCE_BUMP_AMOUNT - DAY_IN_LEDGERS;

/// Aggregated feed values (persistent storage) get the same window.
pub const FEED_BUMP_AMOUNT: u32 = 30 * DAY_IN_LEDGERS;
pub const FEED_LIFETIME_THRESHOLD: u32 = FEED_BUMP_AMOUNT - DAY_IN_LEDGERS;

/// Pending submissions (temporary storage) must outlive the 300 s
/// freshness window in `aggregator::is_fresh`. The network minimum for
/// temporary entries is only 16 ledgers (~80 s), so without this a round
/// can silently expire before enough feeders have submitted. 120 ledgers
/// is ~10 minutes, twice the freshness window.
pub const PENDING_TTL: u32 = 120;

pub fn extend_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(INSTANCE_LIFETIME_THRESHOLD, INSTANCE_BUMP_AMOUNT);
}

pub fn extend_feed(env: &Env, feed_id: &Symbol) {
    env.storage()
        .persistent()
        .extend_ttl(feed_id, FEED_LIFETIME_THRESHOLD, FEED_BUMP_AMOUNT);
}

pub fn extend_pending(env: &Env, feed_id: &Symbol) {
    env.storage()
        .temporary()
        .extend_ttl(feed_id, PENDING_TTL, PENDING_TTL);
}
