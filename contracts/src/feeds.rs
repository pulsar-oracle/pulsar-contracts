use soroban_sdk::{Env, Symbol, Vec};

const FEEDS_KEY: &str = "FEEDS";

fn save(env: &Env, feeds: &Vec<Symbol>) {
    env.storage()
        .instance()
        .set(&Symbol::new(env, FEEDS_KEY), feeds);
}

/// Register a new feed ID. Returns false if it was already registered.
pub fn register_feed(env: &Env, feed_id: Symbol) -> bool {
    let mut feeds = list_feeds(env);
    if feeds.contains(&feed_id) {
        return false;
    }
    feeds.push_back(feed_id);
    save(env, &feeds);
    true
}

/// Deregister a feed ID. Returns false if it was not registered.
pub fn remove_feed(env: &Env, feed_id: &Symbol) -> bool {
    let mut feeds = list_feeds(env);
    match feeds.first_index_of(feed_id) {
        Some(i) => {
            feeds.remove(i);
            save(env, &feeds);
            true
        }
        None => false,
    }
}

/// Return all registered feed IDs
pub fn list_feeds(env: &Env) -> Vec<Symbol> {
    env.storage()
        .instance()
        .get(&Symbol::new(env, FEEDS_KEY))
        .unwrap_or(Vec::new(env))
}

/// Check whether a feed ID is registered
pub fn is_registered(env: &Env, feed_id: &Symbol) -> bool {
    list_feeds(env).contains(feed_id)
}
