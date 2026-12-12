//! Site Registry types. See spec "Site Registry".

use soroban_sdk::{contracttype, Address, BytesN, Vec};

pub use vikaproof_shared::types::{Grade, Verdict};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Site {
    pub owner: Address,
    /// Position in registration order; used as `milestone_id` in attestation calls.
    pub index: u32,
    /// Surveyed coordinates (used for geofencing).
    pub boundary_hash: BytesN<32>,
    /// Title documents bundle.
    pub title_docs_hash: BytesN<32>,
    pub grade: Grade,
    /// Lawyer, surveyor and inspector checks.
    pub attestation_ids: Vec<u64>,
    pub updated_at: u64,
}
