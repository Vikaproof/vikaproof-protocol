//! Cross-contract interfaces.
//!
//! Each trait only generates a client (`<Trait>Client`) so contracts can call each other
//! without depending on each other's crates. Implementing contracts expose functions with
//! the same names, argument types and success types in their own `#[contractimpl]`; they
//! may return `Result<T, Error>`, which is wire-compatible with `T`, and a contract error
//! aborts the calling transaction. See spec "Shared conventions".

use soroban_sdk::{contractclient, Address, BytesN, Env, Vec};

use crate::types::{Attestation, Config, Grade, MilestoneInput, Verdict};

/// Something an inspector can attest on: a Project Escrow, or the Site Registry.
/// Called by the Attestation Registry.
#[contractclient(name = "AttestationTargetClient")]
pub trait AttestationTarget {
    /// Notifies the target of a verdict. Only the stored Attestation Registry may call it.
    fn on_attestation(
        env: Env,
        milestone_id: u32,
        attestation_id: u64,
        inspector: Address,
        verdict: Verdict,
        is_recheck: bool,
    );

    /// Addresses that may not inspect `milestone_id`. The escrow returns the owner, all
    /// payees and all ready signers; the Site Registry returns the owner of the site at
    /// that index.
    fn get_parties(env: Env, milestone_id: u32) -> Vec<Address>;
}

/// Source of truth for genuine projects and the global pause. Implemented by the Factory.
#[contractclient(name = "ProjectIndexClient")]
pub trait ProjectIndex {
    fn is_project(env: Env, escrow: Address) -> bool;
    fn is_paused(env: Env) -> bool;
}

/// Read access to recorded attestations. Implemented by the Attestation Registry.
#[contractclient(name = "AttestationReaderClient")]
pub trait AttestationReader {
    fn get_attestation(env: Env, id: u64) -> Option<Attestation>;
}

/// Read access to site grades. Implemented by the Site Registry, called by the Factory.
#[contractclient(name = "SiteReaderClient")]
pub trait SiteReader {
    fn get_grade(env: Env, site_id: BytesN<32>) -> Option<Grade>;
}

/// Escrow initialisation. Implemented by the Project Escrow, called by the Factory.
#[contractclient(name = "EscrowInitClient")]
pub trait EscrowInit {
    fn init(env: Env, config: Config, milestones: Vec<MilestoneInput>);
}
