//! Test-only stand-ins for the Project Factory and the Attestation Registry.
//!
//! The Factory mock implements the shared `ProjectIndex` trait, so a signature mismatch with
//! `vikaproof_shared::interfaces` fails to compile, and it initialises escrows through
//! `EscrowInitClient`, the same path the real Factory uses.

use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, Vec};
use vikaproof_shared::interfaces::{AttestationTargetClient, EscrowInitClient, ProjectIndex};
use vikaproof_shared::types::{Config, MilestoneInput, Verdict};

use crate::errors::Error;

#[contracttype]
enum MockKey {
    Paused,
}

#[contract]
pub struct MockFactory;

#[contractimpl]
impl MockFactory {
    pub fn set_paused(env: Env, paused: bool) {
        env.storage().instance().set(&MockKey::Paused, &paused);
    }

    /// Calls `escrow.init` as the Factory does after deploying it, so the escrow's
    /// `config.factory.require_auth()` is satisfied by this contract being the caller.
    pub fn init_escrow(env: Env, escrow: Address, config: Config, milestones: Vec<MilestoneInput>) {
        EscrowInitClient::new(&env, &escrow).init(&config, &milestones);
    }
}

#[contractimpl]
impl ProjectIndex for MockFactory {
    fn is_project(_env: Env, _escrow: Address) -> bool {
        true
    }

    fn is_paused(env: Env) -> bool {
        env.storage()
            .instance()
            .get(&MockKey::Paused)
            .unwrap_or(false)
    }
}

/// Test-only stand-in for the Attestation Registry. It calls the escrow through
/// `AttestationTargetClient`, as the real registry does, so the escrow's
/// `config.registry.require_auth()` is satisfied by this contract being the caller, and
/// any drift between the escrow and the shared interface fails here.
#[contract]
pub struct MockRegistry;

#[contractimpl]
impl MockRegistry {
    pub fn attest(
        env: Env,
        target: Address,
        milestone_id: u32,
        attestation_id: u64,
        inspector: Address,
        verdict: Verdict,
        is_recheck: bool,
    ) -> Result<(), Error> {
        AttestationTargetClient::new(&env, &target).on_attestation(
            &milestone_id,
            &attestation_id,
            &inspector,
            &verdict,
            &is_recheck,
        );
        Ok(())
    }

    pub fn parties(env: Env, target: Address, milestone_id: u32) -> Vec<Address> {
        AttestationTargetClient::new(&env, &target).get_parties(&milestone_id)
    }
}
