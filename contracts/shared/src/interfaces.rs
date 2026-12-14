//! Cross-contract interfaces.
//!
//! Each trait only generates a client (`<Trait>Client`) so contracts can call each other
//! without depending on each other's crates. Implementing contracts expose functions with
//! the same names, argument types and success types in their own `#[contractimpl]`; they
//! may return `Result<T, Error>`, which is wire-compatible with `T`, and a contract error
//! aborts the calling transaction. See spec "Shared conventions".

use soroban_sdk::{contractclient, Address, BytesN, Env, Vec};

use crate::types::{Config, Grade, MilestoneInput, Verdict};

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
    /// payees and all ready signers; the Site Registry returns the owner and builders of
    /// the site at that index.
    fn get_parties(env: Env, milestone_id: u32) -> Vec<Address>;
}

/// Source of truth for genuine projects and the global pause. Implemented by the Factory.
#[contractclient(name = "ProjectIndexClient")]
pub trait ProjectIndex {
    fn is_project(env: Env, escrow: Address) -> bool;
    fn is_paused(env: Env) -> bool;
}

/// Read access to sites. Implemented by the Site Registry, called by the Factory.
#[contractclient(name = "SiteReaderClient")]
pub trait SiteReader {
    /// The site's grade, or `None` if there is no such site.
    fn get_grade(env: Env, site_id: BytesN<32>) -> Option<Grade>;

    /// True if `who` is the site's owner or one of its builders; false for an unknown site.
    fn can_build(env: Env, site_id: BytesN<32>, who: Address) -> bool;
}

/// Escrow initialisation. Implemented by the Project Escrow, called by the Factory.
#[contractclient(name = "EscrowInitClient")]
pub trait EscrowInit {
    fn init(env: Env, config: Config, milestones: Vec<MilestoneInput>);
}
