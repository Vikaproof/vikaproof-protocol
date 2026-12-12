//! Site Registry: records each verified plot and its grade, so a project cannot start on
//! land that failed the check. Acts as an attestation target, with `milestone_id` set to
//! the site's index. See spec "Site Registry".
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
pub use types::{Grade, Site, SiteAttestation, Verdict};

#[contract]
pub struct SiteRegistry;

#[contractimpl]
impl SiteRegistry {
    /// Stores config. Governance auth, once. See spec "Site Registry".
    pub fn init(
        env: Env,
        governance: Address,
        operator: Address,
        registry: Address,
    ) -> Result<(), Error> {
        todo!()
    }

    /// Creates a site in Pending with the next index. Returns `site_id` (hash of owner and
    /// boundary). Owner auth. See spec "Site Registry".
    pub fn register_site(
        env: Env,
        owner: Address,
        boundary_hash: BytesN<32>,
        title_docs_hash: BytesN<32>,
    ) -> Result<BytesN<32>, Error> {
        todo!()
    }

    /// Sets the grade. Every ID passed must already be in the site's `attestations`;
    /// `Approved` and `ApprovedWithRisk` need at least one of them with verdict `Pass`.
    /// Operator auth. See spec "Site Registry".
    pub fn record_grade(
        env: Env,
        site_id: BytesN<32>,
        grade: Grade,
        attestation_ids: Vec<u64>,
    ) -> Result<(), Error> {
        todo!()
    }

    /// New documents reset the grade to Pending. Owner auth. See spec "Site Registry".
    pub fn update_documents(
        env: Env,
        site_id: BytesN<32>,
        title_docs_hash: BytesN<32>,
    ) -> Result<(), Error> {
        todo!()
    }

    /// Records `(attestation_id, verdict)` on the site at index `milestone_id` while it is
    /// Pending. Registry auth only. Implements `AttestationTarget`.
    /// See spec "Site Registry".
    pub fn on_attestation(
        env: Env,
        milestone_id: u32,
        attestation_id: u64,
        inspector: Address,
        verdict: Verdict,
        is_recheck: bool,
    ) -> Result<(), Error> {
        todo!()
    }

    /// Rotates the operator key. Governance auth. See spec "Site Registry".
    pub fn set_operator(env: Env, new: Address) -> Result<(), Error> {
        todo!()
    }

    /// Owner of the site at index `milestone_id`. Implements `AttestationTarget`.
    /// See spec "Site Registry".
    pub fn get_parties(env: Env, milestone_id: u32) -> Result<Vec<Address>, Error> {
        todo!()
    }

    /// See spec "Site Registry".
    pub fn get_site(env: Env, site_id: BytesN<32>) -> Result<Site, Error> {
        todo!()
    }

    /// Implements `SiteReader`, for the Factory. See spec "Site Registry".
    pub fn get_grade(env: Env, site_id: BytesN<32>) -> Option<Grade> {
        todo!()
    }

    /// See spec "Shared conventions".
    pub fn version(_env: Env) -> u32 {
        1
    }
}
