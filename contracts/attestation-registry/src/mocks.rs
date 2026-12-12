//! Test-only stand-ins for the Factory and attestation targets.
//!
//! They implement the shared interface traits, so a signature mismatch with
//! `vikaproof_shared::interfaces` fails to compile.

use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, Vec};
use vikaproof_shared::interfaces::{AttestationTarget, ProjectIndex};
use vikaproof_shared::types::Verdict;

#[contracttype]
enum MockKey {
    Project(Address),
    Parties,
}

/// A Factory whose project list is set by the test.
#[contract]
pub struct MockFactory;

#[contractimpl]
impl MockFactory {
    pub fn set_project(env: Env, escrow: Address, is_project: bool) {
        env.storage()
            .instance()
            .set(&MockKey::Project(escrow), &is_project);
    }
}

#[contractimpl]
impl ProjectIndex for MockFactory {
    fn is_project(env: Env, escrow: Address) -> bool {
        env.storage()
            .instance()
            .get(&MockKey::Project(escrow))
            .unwrap_or(false)
    }

    fn is_paused(_env: Env) -> bool {
        false
    }
}

/// An escrow or Site Registry whose parties are set by the test (the same list for every
/// milestone).
#[contract]
pub struct MockTarget;

#[contractimpl]
impl MockTarget {
    pub fn set_parties(env: Env, parties: Vec<Address>) {
        env.storage().instance().set(&MockKey::Parties, &parties);
    }
}

#[contractimpl]
impl AttestationTarget for MockTarget {
    fn on_attestation(
        _env: Env,
        _milestone_id: u32,
        _attestation_id: u64,
        _inspector: Address,
        _verdict: Verdict,
        _is_recheck: bool,
    ) {
    }

    fn get_parties(env: Env, _milestone_id: u32) -> Vec<Address> {
        env.storage()
            .instance()
            .get(&MockKey::Parties)
            .unwrap_or(Vec::new(&env))
    }
}
