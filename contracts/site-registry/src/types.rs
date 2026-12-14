//! Site Registry types. See spec "Site Registry".

use soroban_sdk::{contracttype, Address, BytesN, Vec};

pub use vikaproof_shared::types::{Grade, Verdict};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Site {
    /// The applicant whose right to build on this land was verified by the land check
    /// (their own title, inheritance papers or the title holder's signed consent). Not
    /// necessarily the legal title holder.
    pub owner: Address,
    /// Position in registration order; used as `milestone_id` in attestation calls.
    pub index: u32,
    /// Surveyed coordinates (used for geofencing).
    pub boundary_hash: BytesN<32>,
    /// Title documents bundle.
    pub title_docs_hash: BytesN<32>,
    pub grade: Grade,
    /// Lawyer, surveyor and inspector checks recorded by `on_attestation` while Pending,
    /// at most `MAX_SITE_ATTESTATIONS`. Cleared by `update_documents`.
    pub attestations: Vec<SiteAttestation>,
    /// Addresses the owner allows to create projects on this site, at most `MAX_BUILDERS`.
    pub builders: Vec<Address>,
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
