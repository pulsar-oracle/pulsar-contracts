use crate::errors::Error;
use crate::types::Config;
use soroban_sdk::{Env, Symbol};

const CONFIG_KEY: &str = "CONFIG";

/// Defaults used until the admin calls `set_config`. They match the
/// behavior of earlier versions, which hardcoded both values.
pub const DEFAULT_MIN_SUBMISSIONS: u32 = 3;
pub const DEFAULT_MAX_AGE: u64 = 300;

/// Upper bound on `max_age`. Pending rounds are kept in temporary storage
/// for twice this long, so it also bounds how long that storage is held.
pub const MAX_MAX_AGE: u64 = 86_400;

pub fn get(env: &Env) -> Config {
    env.storage()
        .instance()
        .get(&Symbol::new(env, CONFIG_KEY))
        .unwrap_or(Config {
            min_submissions: DEFAULT_MIN_SUBMISSIONS,
            max_age: DEFAULT_MAX_AGE,
        })
}

pub fn set(env: &Env, config: &Config) -> Result<(), Error> {
    if config.min_submissions < 1 {
        return Err(Error::InvalidMinSubmissions);
    }
    if config.max_age < 1 || config.max_age > MAX_MAX_AGE {
        return Err(Error::InvalidMaxAge);
    }
    env.storage()
        .instance()
        .set(&Symbol::new(env, CONFIG_KEY), config);
    Ok(())
}
