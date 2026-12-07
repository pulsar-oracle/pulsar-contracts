use soroban_sdk::{Address, Env, Symbol};

const ADMIN_KEY: &str = "ADMIN";

/// Return the current admin.
pub fn get_admin(env: &Env) -> Address {
    env.storage()
        .instance()
        .get(&Symbol::new(env, ADMIN_KEY))
        .expect("admin not set")
}

/// Require that the caller is the configured admin, returning it.
pub fn require_admin(env: &Env) -> Address {
    let admin = get_admin(env);
    admin.require_auth();
    admin
}

/// Store the admin. Called by the constructor and by `set_admin`, which
/// checks authorization first.
pub fn set_admin(env: &Env, new_admin: &Address) {
    env.storage()
        .instance()
        .set(&Symbol::new(env, ADMIN_KEY), new_admin);
}
