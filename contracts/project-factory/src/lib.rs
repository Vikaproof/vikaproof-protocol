//! Project Factory: deploys one Project Escrow per project from a stored Wasm hash, is the
//! source of truth for which escrows are genuine, and holds the global pause flag.
//! See spec "Project Factory".
#![no_std]
// Function bodies are stubs until each feature lands; remove once all are implemented.
#![allow(unused_variables)]

pub mod errors;
pub mod events;
pub mod storage;
pub mod types;

#[cfg(test)]
mod test;

use soroban_sdk::{contract, contractimpl, Address, BytesN, Env, Vec};

pub use errors::Error;
pub use types::MilestoneInput;

#[contract]
pub struct ProjectFactory;

#[contractimpl]
impl ProjectFactory {
    /// Stores config. Governance auth, once. See spec "Project Factory".
    pub fn init(
        env: Env,
        governance: Address,
        registry: Address,
        site_registry: Address,
        escrow_wasm_hash: BytesN<32>,
        payee_delay: u64,
        ready_timeout: u64,
    ) -> Result<(), Error> {
        todo!()
    }

    /// Checks the site through `SiteReader::get_grade`, deploys an escrow at a
    /// deterministic address from `salt`, calls its `init` through `EscrowInit` (copying
    /// `payee_delay` from `PayeeDelay` and `ready_timeout` from `ReadyTimeout`), records it and returns its address. Owner auth.
    /// Fails with `Paused` when paused and `TokenNotAllowed` for a token not on the
    /// allowlist. See spec "Project Factory".
    pub fn create_project(
        env: Env,
        owner: Address,
        token: Address,
        site_id: BytesN<32>,
        milestones: Vec<MilestoneInput>,
        salt: BytesN<32>,
    ) -> Result<Address, Error> {
        todo!()
    }

    /// Implements `ProjectIndex`. See spec "Project Factory".
    pub fn is_project(env: Env, escrow: Address) -> bool {
        todo!()
    }

    /// Global pause flag, checked by every escrow in `fund` and `release`. Implements
    /// `ProjectIndex`. See spec "Project Factory" and "Governance > Pause".
    pub fn is_paused(env: Env) -> bool {
        todo!()
    }

    /// The owner's escrows. See spec "Project Factory".
    pub fn list_projects(env: Env, owner: Address) -> Vec<Address> {
        todo!()
    }

    /// New projects use the new escrow code; existing projects are unchanged.
    /// Governance auth. See spec "Project Factory".
    // TODO(timelock): gate behind propose/execute in its own PR
    pub fn set_escrow_wasm(env: Env, hash: BytesN<32>) -> Result<(), Error> {
        todo!()
    }

    /// Adds or removes a token from the allowlist. Governance auth.
    /// See spec "Project Factory".
    pub fn set_token_allowed(env: Env, token: Address, allowed: bool) -> Result<(), Error> {
        todo!()
    }

    /// Sets `PayeeDelay` for new projects; existing projects keep theirs. Governance auth.
    /// See spec "Project Factory".
    pub fn set_payee_delay(env: Env, seconds: u64) -> Result<(), Error> {
        todo!()
    }

    /// Sets `ReadyTimeout` for new projects; existing projects keep theirs. Governance auth.
    /// See spec "Project Factory".
    pub fn set_ready_timeout(env: Env, seconds: u64) -> Result<(), Error> {
        todo!()
    }

    /// Sets the global pause flag. Governance auth.
    /// See spec "Project Factory" and "Governance > Pause".
    pub fn pause(env: Env) -> Result<(), Error> {
        todo!()
    }

    /// Clears the global pause flag. Governance auth.
    /// See spec "Project Factory" and "Governance > Pause".
    pub fn unpause(env: Env) -> Result<(), Error> {
        todo!()
    }

    /// See spec "Shared conventions".
    pub fn version(_env: Env) -> u32 {
        1
    }
}
