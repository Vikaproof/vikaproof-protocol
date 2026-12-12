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
    /// Lawyer, surveyor and inspector checks, recorded by `on_attestation`.
    pub attestations: Vec<SiteAttestation>,
    pub updated_at: u64,
}

/// An attestation recorded on a site while it was Pending.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SiteAttestation {
    /// Attestation Registry ID.
    pub id: u64,
    pub verdict: Verdict,
}
