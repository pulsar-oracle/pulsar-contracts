use soroban_sdk::{Address, Env, Symbol};

const ADMIN_KEY: &str = "ADMIN";

/// Set the contract admin. Can only be called once.
pub fn initialize(env: &Env, admin: Address) {
    let key = Symbol::new(env, ADMIN_KEY);
    assert!(!env.storage().instance().has(&key), "already initialized");
    env.storage().instance().set(&key, &admin);
}

/// Return the current admin.
pub fn get_admin(env: &Env) -> Address {
    env.storage()
        .instance()
        .get(&Symbol::new(env, ADMIN_KEY))
        .expect("contract not initialized")
}

/// Require that the caller is the configured admin, returning it.
pub fn require_admin(env: &Env) -> Address {
    let admin = get_admin(env);
    admin.require_auth();
    admin
}

/// Replace the admin. Callers must have authorized the change.
pub fn set_admin(env: &Env, new_admin: &Address) {
    env.storage()
        .instance()
        .set(&Symbol::new(env, ADMIN_KEY), new_admin);
}
