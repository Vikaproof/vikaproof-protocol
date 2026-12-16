//! Test-only contracts.

use soroban_sdk::{contract, contractimpl, Address, Env, Vec};
use vikaproof_shared::interfaces::AttestationTargetClient;

use crate::errors::Error;
use crate::types::Verdict;

/// Calls a target through `AttestationTargetClient`, as the Attestation Registry does.
/// Registered at an address other than the stored registry, it plays an impostor.
#[contract]
pub struct MockCaller;

#[contractimpl]
impl MockCaller {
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
