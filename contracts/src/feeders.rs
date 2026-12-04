use soroban_sdk::{Address, Env, Symbol, Vec};

const FEEDERS_KEY: &str = "FEEDERS";

/// Return all feeders authorized to submit data
pub fn list_feeders(env: &Env) -> Vec<Address> {
    env.storage()
        .instance()
        .get(&Symbol::new(env, FEEDERS_KEY))
        .unwrap_or(Vec::new(env))
}

fn save(env: &Env, feeders: &Vec<Address>) {
    env.storage()
        .instance()
        .set(&Symbol::new(env, FEEDERS_KEY), feeders);
}

/// Authorize a feeder. Returns false if it was already authorized.
pub fn add_feeder(env: &Env, feeder: Address) -> bool {
    let mut feeders = list_feeders(env);
    if feeders.contains(&feeder) {
        return false;
    }
    feeders.push_back(feeder);
    save(env, &feeders);
    true
}

/// Revoke a feeder. Returns false if it was not authorized.
pub fn remove_feeder(env: &Env, feeder: &Address) -> bool {
    let mut feeders = list_feeders(env);
    match feeders.first_index_of(feeder) {
        Some(i) => {
            feeders.remove(i);
            save(env, &feeders);
            true
        }
        None => false,
    }
}
