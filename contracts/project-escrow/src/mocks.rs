//! Test-only stand-in for the Project Factory.
//!
//! It implements the shared `ProjectIndex` trait, so a signature mismatch with
//! `vikaproof_shared::interfaces` fails to compile, and it initialises escrows through
//! `EscrowInitClient`, the same path the real Factory uses.

use soroban_sdk::{contract, contractimpl, contracttype, Address, Env, Vec};
use vikaproof_shared::interfaces::{EscrowInitClient, ProjectIndex};
use vikaproof_shared::types::{Config, MilestoneInput};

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
