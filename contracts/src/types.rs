use soroban_sdk::{contracttype, Symbol};

/// A single data point submitted by a feeder node
#[contracttype]
#[derive(Clone)]
pub struct Submission {
    pub feeder: soroban_sdk::Address,
    pub value: i128,
    pub timestamp: u64,
}

/// Aggregation parameters, set by the admin
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Config {
    /// Distinct authorized feeders needed to close a round
    pub min_submissions: u32,
    /// Seconds a pending submission stays eligible for its round
    pub max_age: u64,
}

/// The aggregated feed value stored on-chain
#[contracttype]
pub struct DataFeed {
    pub feed_id: Symbol,
    pub value: i128,
    pub timestamp: u64,
    pub submissions: u32,
}
