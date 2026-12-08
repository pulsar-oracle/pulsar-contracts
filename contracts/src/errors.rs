use soroban_sdk::contracterror;

/// Errors returned by the contract. Release builds strip panic messages, so
/// clients only see a generic VM error for a panic; a typed error reaches
/// them as `Error(Contract, #N)` with a stable code.
#[contracterror]
#[derive(Copy, Clone, Debug, Eq, PartialEq, PartialOrd, Ord)]
#[repr(u32)]
pub enum Error {
    /// `submit` was called with zero or a negative value
    InvalidValue = 1,
    /// The feed hasn't been registered, or was removed
    FeedNotRegistered = 2,
    /// The feeder isn't on the admin's allowlist
    FeederNotAuthorized = 3,
    /// `set_config` was given `min_submissions` of 0
    InvalidMinSubmissions = 4,
    /// `set_config` was given a `max_age` outside 1..=86400
    InvalidMaxAge = 5,
}
