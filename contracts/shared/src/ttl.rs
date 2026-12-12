//! TTL extension helpers. See spec "Shared conventions > Storage and TTL".
//!
//! Check current network limits at lab.stellar.org/network-limits; `BUMP_AMOUNT` must stay
//! below the network's maximum entry TTL.

use soroban_sdk::{Env, IntoVal, Val};

/// Ledgers per day at ~5 seconds per ledger.
pub const DAY_IN_LEDGERS: u32 = 17_280;
/// Extend an entry once its remaining TTL drops below this.
pub const BUMP_THRESHOLD: u32 = 30 * DAY_IN_LEDGERS;
/// Extend an entry to this many ledgers.
pub const BUMP_AMOUNT: u32 = 120 * DAY_IN_LEDGERS;

/// Extends the current contract's instance storage, which also extends its code.
pub fn bump_instance(env: &Env) {
    env.storage()
        .instance()
        .extend_ttl(BUMP_THRESHOLD, BUMP_AMOUNT);
}

/// Extends a persistent entry. The entry must exist.
pub fn bump_persistent<K>(env: &Env, key: &K)
where
    K: IntoVal<Env, Val>,
{
    env.storage()
        .persistent()
        .extend_ttl(key, BUMP_THRESHOLD, BUMP_AMOUNT);
}

#[cfg(test)]
mod test {
    use super::*;
    use soroban_sdk::{contract, symbol_short, testutils::storage::Persistent as _};

    #[contract]
    struct Dummy;

    #[test]
    fn bump_persistent_extends_to_bump_amount() {
        let env = Env::default();
        let id = env.register(Dummy, ());
        let key = symbol_short!("k");
        env.as_contract(&id, || {
            env.storage().persistent().set(&key, &1u32);
            bump_persistent(&env, &key);
            assert_eq!(env.storage().persistent().get_ttl(&key), BUMP_AMOUNT);
        });
    }
}
