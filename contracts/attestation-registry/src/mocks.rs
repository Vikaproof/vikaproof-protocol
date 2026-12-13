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
    Calls,
    Fail,
}

/// One recorded `on_attestation` call.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OnAttestationCall {
    pub milestone_id: u32,
    pub attestation_id: u64,
    pub inspector: Address,
    pub verdict: Verdict,
    pub is_recheck: bool,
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
/// milestone). It records each `on_attestation` call and can be told to fail.
#[contract]
pub struct MockTarget;

#[contractimpl]
impl MockTarget {
    pub fn set_parties(env: Env, parties: Vec<Address>) {
        env.storage().instance().set(&MockKey::Parties, &parties);
    }

    /// When true, `on_attestation` panics.
    pub fn set_fail(env: Env, fail: bool) {
        env.storage().instance().set(&MockKey::Fail, &fail);
    }

    pub fn calls(env: Env) -> Vec<OnAttestationCall> {
        env.storage()
            .instance()
            .get(&MockKey::Calls)
            .unwrap_or(Vec::new(&env))
    }
}

#[contractimpl]
impl AttestationTarget for MockTarget {
    fn on_attestation(
        env: Env,
        milestone_id: u32,
        attestation_id: u64,
        inspector: Address,
        verdict: Verdict,
        is_recheck: bool,
    ) {
        if env
            .storage()
            .instance()
            .get(&MockKey::Fail)
            .unwrap_or(false)
        {
            panic!("mock target: on_attestation failed");
        }
        let mut calls = Self::calls(env.clone());
        calls.push_back(OnAttestationCall {
            milestone_id,
            attestation_id,
            inspector,
            verdict,
            is_recheck,
        });
        env.storage().instance().set(&MockKey::Calls, &calls);
    }

    fn get_parties(env: Env, _milestone_id: u32) -> Vec<Address> {
        env.storage()
            .instance()
            .get(&MockKey::Parties)
            .unwrap_or(Vec::new(&env))
    }
}
